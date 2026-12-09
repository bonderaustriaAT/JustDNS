// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Shared listener guards: accept with backoff, connection caps and an idle
//! timeout for every stream transport (TCP/53, DoT, DoH, module web server).

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use hyper_util::rt::{TokioExecutor, TokioTimer};
use hyper_util::server::conn::auto;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, Sleep};
use tracing::warn;

/// Open connections per stream listener.
pub const MAX_CONNECTIONS: usize = 512;
/// TLS handshake deadline.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// A connection with no read or write progress for this long is closed.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(15);
/// HTTP request header deadline (DoH, module web server).
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Pause after a failed `accept`/`recv` before trying again.
pub const ERROR_BACKOFF: Duration = Duration::from_millis(100);

/// Concurrent HTTP/2 streams per connection.
const MAX_HTTP2_STREAMS: u32 = 64;

/// The HTTP server builder for DoH and the module web server: header read deadline,
/// HTTP/2 keepalive and a cap on concurrent streams per connection.
pub fn http_builder() -> auto::Builder<TokioExecutor> {
    let mut builder = auto::Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT);
    builder
        .http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(MAX_HTTP2_STREAMS)
        .keep_alive_interval(IDLE_TIMEOUT)
        .keep_alive_timeout(HEADER_READ_TIMEOUT);
    builder
}

/// A per-listener connection cap.
pub fn connection_limit() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(MAX_CONNECTIONS))
}

/// Wait for a free connection slot, then accept. Accept errors (EMFILE, a
/// reset before accept, ...) are logged and retried after a short backoff, so
/// they never end the listener.
pub async fn accept(
    listener: &TcpListener,
    limit: &Arc<Semaphore>,
) -> (TcpStream, SocketAddr, OwnedSemaphorePermit) {
    let permit = limit
        .clone()
        .acquire_owned()
        .await
        .expect("connection semaphore is never closed");
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => return (stream, peer, permit),
            Err(error) => {
                warn!(%error, "accept failed, retrying");
                tokio::time::sleep(ERROR_BACKOFF).await;
            }
        }
    }
}

/// A stream that fails with `TimedOut` once neither a read nor a write has made
/// progress for `timeout`.
pub struct IdleTimeout<S> {
    inner: S,
    timeout: Duration,
    /// Limit in seconds set later (reverse-proxy connections), 0 = `timeout`.
    long: Option<Arc<AtomicU64>>,
    last: Instant,
    deadline: Pin<Box<Sleep>>,
}

impl<S> IdleTimeout<S> {
    pub fn new(inner: S, timeout: Duration) -> Self {
        Self {
            inner,
            timeout,
            long: None,
            last: Instant::now(),
            deadline: Box::pin(tokio::time::sleep(timeout)),
        }
    }

    /// Use the seconds in `limit` instead once they are set.
    pub fn with_long(mut self, limit: Arc<AtomicU64>) -> Self {
        self.long = Some(limit);
        self
    }

    fn limit(&self) -> Duration {
        match self.long.as_ref().map(|secs| secs.load(Ordering::Relaxed)) {
            Some(secs) if secs > 0 => Duration::from_secs(secs),
            _ => self.timeout,
        }
    }

    fn touch(&mut self) {
        self.last = Instant::now();
        let next = self.last + self.limit();
        self.deadline.as_mut().reset(next);
    }

    fn check<T>(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<T>> {
        loop {
            match self.deadline.as_mut().poll(cx) {
                Poll::Ready(()) => {
                    let due = self.last + self.limit();
                    if due <= Instant::now() {
                        return Poll::Ready(Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "connection idle timeout",
                        )));
                    }
                    self.deadline.as_mut().reset(due);
                }
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for IdleTimeout<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_read(cx, buf) {
            Poll::Ready(result) => {
                this.touch();
                Poll::Ready(result)
            }
            Poll::Pending => this.check(cx),
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for IdleTimeout<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write(cx, buf) {
            Poll::Ready(result) => {
                this.touch();
                Poll::Ready(result)
            }
            Poll::Pending => this.check(cx),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_flush(cx) {
            Poll::Ready(result) => Poll::Ready(result),
            Poll::Pending => this.check(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write_vectored(cx, bufs) {
            Poll::Ready(result) => {
                this.touch();
                Poll::Ready(result)
            }
            Poll::Pending => this.check(cx),
        }
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn idle_read_times_out() {
        let (_client, server) = tokio::io::duplex(64);
        let mut stream = IdleTimeout::new(server, Duration::from_millis(50));
        let mut buf = [0u8; 1];
        let error = stream.read(&mut buf).await.expect_err("idle read fails");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }
}
