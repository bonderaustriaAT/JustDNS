// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! RDP desktop session over WebSocket.

use std::io::Cursor;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

use ironrdp::connector::{self, ClientConnector, ConnectionOutcome};
use ironrdp::graphics::image_processing::PixelFormat;
use ironrdp::pdu::gcc;
use ironrdp::pdu::input::fast_path::FastPathInputEvent;
use ironrdp::pdu::input::mouse::{MousePdu, PointerFlags};
use ironrdp::pdu::rdp::capability_sets;
use ironrdp::pdu::rdp::client_info::PerformanceFlags;
use ironrdp::session::image::DecodedImage;
use ironrdp::session::{ActiveStageBuilder, ActiveStageOutput};
use ironrdp::connector::sspi;
use ironrdp_async::{Framed, FramedWrite, NetworkClient};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tracing::{debug, info};
use zeroize::Zeroizing;

const RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const IDLE_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct RdpTarget {
    pub address: String,
    pub port: u16,
    pub username: String,
    pub password: Zeroizing<String>,
    pub domain: Option<String>,
    pub width: u16,
    pub height: u16,
    pub allow: fn(IpAddr) -> bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RdpClientMsg {
    MouseMove { x: u16, y: u16 },
    MouseButton { x: u16, y: u16, button: u8, down: bool },
    MouseWheel { x: u16, y: u16, delta: i16, horizontal: bool },
    KeyDown { code: u16, extended: bool },
    KeyUp { code: u16, extended: bool },
    Resize { width: u16, height: u16 },
    Close,
}

#[derive(Clone, Debug)]
pub enum RdpServerMsg {
    Frame { png: Vec<u8>, x: u16, y: u16, width: u16, height: u16 },
    Ready { width: u16, height: u16 },
    Error { code: RdpErrorCode, message: String },
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RdpErrorCode {
    TargetNotAllowed,
    Unreachable,
    AuthFailed,
    Timeout,
    Failed,
}

struct NoopNetworkClient;

impl NetworkClient for NoopNetworkClient {
    fn send(
        &mut self,
        _request: &sspi::generator::NetworkRequest,
    ) -> impl std::future::Future<Output = ironrdp::connector::ConnectorResult<Vec<u8>>> {
        std::future::ready(Err(ironrdp::connector::ConnectorError::new(
            "Kerberos not supported",
            ironrdp::connector::ConnectorErrorKind::General,
        )))
    }
}

fn error(code: RdpErrorCode, message: impl Into<String>) -> RdpServerMsg {
    RdpServerMsg::Error { code, message: message.into() }
}

fn resolve(address: &str, port: u16) -> std::io::Result<SocketAddr> {
    (address, port)
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no address found"))
}

fn encode_region_png(image: &DecodedImage, x: u16, y: u16, w: u16, h: u16) -> Option<Vec<u8>> {
    let img_w = image.width() as u16;
    let img_h = image.height() as u16;
    let x = x.min(img_w);
    let y = y.min(img_h);
    let w = w.min(img_w.saturating_sub(x));
    let h = h.min(img_h.saturating_sub(y));
    if w == 0 || h == 0 {
        return None;
    }

    let stride = image.width() as usize * 4;
    let data = image.data();
    let mut rgba_buf = Vec::with_capacity(w as usize * h as usize * 4);
    for row in y..(y + h) {
        let start = row as usize * stride + x as usize * 4;
        let end = start + w as usize * 4;
        if end <= data.len() {
            rgba_buf.extend_from_slice(&data[start..end]);
        }
    }

    let mut png_out = Vec::new();
    {
        let mut encoder = png::Encoder::new(Cursor::new(&mut png_out), u32::from(w), u32::from(h));
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgba_buf).ok()?;
    }
    if png_out.len() > MAX_FRAME_BYTES {
        return None;
    }
    Some(png_out)
}

pub async fn run(
    target: RdpTarget,
    mut rx: mpsc::Receiver<RdpClientMsg>,
    tx: mpsc::Sender<RdpServerMsg>,
) {
    if let Err(e) = run_inner(target, &mut rx, &tx).await {
        let _ = tx.send(error(RdpErrorCode::Failed, e.to_string())).await;
    }
    let _ = tx.send(RdpServerMsg::Closed).await;
}

async fn run_inner(
    target: RdpTarget,
    rx: &mut mpsc::Receiver<RdpClientMsg>,
    tx: &mpsc::Sender<RdpServerMsg>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // Resolve
    let addr = match timeout(RESOLVE_TIMEOUT, tokio::task::spawn_blocking({
        let address = target.address.clone();
        let port = target.port;
        move || resolve(&address, port)
    })).await {
        Ok(Ok(Ok(addr))) => addr,
        Ok(Ok(Err(e))) => {
            let _ = tx.send(error(RdpErrorCode::Unreachable, e.to_string())).await;
            return Ok(());
        }
        _ => {
            let _ = tx.send(error(RdpErrorCode::Timeout, "DNS timeout")).await;
            return Ok(());
        }
    };

    if !(target.allow)(addr.ip()) {
        let _ = tx.send(error(RdpErrorCode::TargetNotAllowed, "target address not allowed")).await;
        return Ok(());
    }

    debug!(address = %addr, "RDP connecting");

    // TCP connect
    let tcp = match timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(e)) => {
            let _ = tx.send(error(RdpErrorCode::Unreachable, e.to_string())).await;
            return Ok(());
        }
        Err(_) => {
            let _ = tx.send(error(RdpErrorCode::Timeout, "TCP timeout")).await;
            return Ok(());
        }
    };

    let client_addr = tcp.local_addr()?;
    let domain = target.domain.as_deref().unwrap_or("");

    #[allow(deprecated)]
    let config = connector::Config {
        desktop_size: connector::DesktopSize {
            width: target.width,
            height: target.height,
        },
        monitor_layout: None,
        desktop_scale_factor: 0,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: None,
        monitor_extended_layout: None,
        relative_mouse_input: false,
        enable_tls: true,
        enable_credssp: true,
        enable_standard_rdp_security: false,
        credentials: connector::Credentials::UsernamePassword {
            username: target.username.clone(),
            password: target.password.as_str().to_owned(),
        },
        domain: if domain.is_empty() { None } else { Some(domain.to_owned()) },
        client_build: 0,
        client_name: "JustDNS".to_owned(),
        keyboard_type: gcc::KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_functional_keys_count: 12,
        keyboard_layout: 0x0409, // US English
        connection_type: gcc::ConnectionType::Lan,
        ime_file_name: String::new(),
        bitmap: None,
        dig_product_id: String::new(),
        client_dir: String::new(),
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: capability_sets::RailSupportLevel::empty(),
        platform: capability_sets::MajorPlatformType::UNSPECIFIED,
        hardware_id: None,
        request_data: None,
        autologon: false,
        enable_audio_playback: false,
        enable_audio_capture: false,
        redirect_multiple_audio_devices: false,
        audio_playback_mode: None,
        performance_flags: PerformanceFlags::DISABLE_WALLPAPER
            | PerformanceFlags::DISABLE_FULLWINDOWDRAG
            | PerformanceFlags::DISABLE_MENUANIMATIONS
            | PerformanceFlags::DISABLE_THEMING,
        license_cache: None,
        timezone_info: Default::default(),
        dynamic_time_zone: None,
        compression_type: None,
        enable_server_pointer: true,
        pointer_software_rendering: true,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: false,
        rdp_version: gcc::RdpVersion::V5_PLUS,
    };

    let mut connector = ClientConnector::new(config, client_addr);

    // X.224 negotiation
    let mut framed = ironrdp_tokio::TokioFramed::new(tcp);
    let should_upgrade = ironrdp_async::connect_begin(&mut framed, &mut connector).await
        .map_err(|e| format!("RDP negotiation: {e}"))?;

    // TLS upgrade
    let initial_stream = framed.into_inner_no_leftover();
    let (tls_stream, tls_cert) = ironrdp_tls::upgrade_with_certificate_validation(
        initial_stream,
        &target.address,
        ironrdp_tls::CertificateValidation::DangerouslyAcceptInvalidCertificate,
    ).await.map_err(|e| format!("TLS upgrade: {e}"))?;

    let upgraded = ironrdp_async::mark_as_upgraded(should_upgrade, &mut connector);
    let server_public_key = ironrdp_tls::extract_tls_server_public_key(&tls_cert)
        .ok_or("failed to extract server public key")?
        .to_owned();

    let mut framed = ironrdp_tokio::TokioFramed::new(tls_stream);

    // NLA / CredSSP finalize
    let mut network_client = NoopNetworkClient;
    let connection_result = ironrdp_async::connect_finalize(
        upgraded,
        connector,
        &mut framed,
        &mut network_client,
        target.address.clone().into(),
        server_public_key,
        None,
    ).await.and_then(ConnectionOutcome::into_connected)
        .map_err(|e| {
            let msg = e.to_string();
            if msg.contains("LOGON_FAILED") || msg.contains("CredSSP") || msg.contains("Authentication") {
                let _ = tx.try_send(error(RdpErrorCode::AuthFailed, msg.clone()));
            }
            msg
        })?;

    info!("RDP connected");

    let desktop_w = connection_result.desktop_size.width;
    let desktop_h = connection_result.desktop_size.height;

    let mut image = DecodedImage::new(PixelFormat::RgbA32, desktop_w, desktop_h);

    let mut active_stage = ActiveStageBuilder {
        static_channels: connection_result.static_channels,
        user_channel_id: connection_result.user_channel_id,
        io_channel_id: connection_result.io_channel_id,
        message_channel_id: connection_result.message_channel_id,
        share_id: connection_result.share_id,
        compression_type: connection_result.compression_type,
        enable_server_pointer: connection_result.enable_server_pointer,
        pointer_software_rendering: connection_result.pointer_software_rendering,
    }.build();

    let _ = tx.send(RdpServerMsg::Ready { width: desktop_w, height: desktop_h }).await;

    // Main loop
    let idle_deadline = tokio::time::Instant::now() + IDLE_TIMEOUT;
    let mut idle_timer = tokio::time::interval(Duration::from_secs(60));
    idle_timer.tick().await;

    loop {
        tokio::select! {
            pdu = framed.read_pdu() => {
                let (action, frame) = pdu.map_err(|e| format!("RDP read: {e}"))?;
                let outputs = active_stage.process(&mut image, action, &frame, None)
                    .map_err(|e| format!("RDP process: {e}"))?;
                for output in outputs {
                    match output {
                        ActiveStageOutput::ResponseFrame(resp) => {
                            framed.write_all(&resp).await
                                .map_err(|e| format!("RDP write: {e}"))?;
                        }
                        ActiveStageOutput::GraphicsUpdate(region) => {
                            let rw = region.right.saturating_sub(region.left) + 1;
                            let rh = region.bottom.saturating_sub(region.top) + 1;
                            if let Some(png) = encode_region_png(&image, region.left, region.top, rw, rh) {
                                let _ = tx.send(RdpServerMsg::Frame {
                                    png,
                                    x: region.left,
                                    y: region.top,
                                    width: rw,
                                    height: rh,
                                }).await;
                            }
                        }
                        ActiveStageOutput::Terminate(_) => return Ok(()),
                        _ => {}
                    }
                }
            }
            msg = rx.recv() => {
                let Some(msg) = msg else { return Ok(()) };
                match msg {
                    RdpClientMsg::Close => return Ok(()),
                    RdpClientMsg::MouseMove { x, y } => {
                        let event = FastPathInputEvent::MouseEvent(MousePdu {
                            flags: PointerFlags::MOVE,
                            number_of_wheel_rotation_units: 0,
                            x_position: x,
                            y_position: y,
                        });
                        send_input(&mut active_stage, &mut image, &mut framed, &[event]).await?;
                    }
                    RdpClientMsg::MouseButton { x, y, button, down } => {
                        let btn_flag = match button {
                            0 => PointerFlags::LEFT_BUTTON,
                            1 => PointerFlags::MIDDLE_BUTTON_OR_WHEEL,
                            2 => PointerFlags::RIGHT_BUTTON,
                            _ => continue,
                        };
                        let flags = if down { btn_flag | PointerFlags::DOWN } else { btn_flag };
                        let event = FastPathInputEvent::MouseEvent(MousePdu {
                            flags,
                            number_of_wheel_rotation_units: 0,
                            x_position: x,
                            y_position: y,
                        });
                        send_input(&mut active_stage, &mut image, &mut framed, &[event]).await?;
                    }
                    RdpClientMsg::MouseWheel { x, y, delta, horizontal } => {
                        let wheel = if horizontal {
                            PointerFlags::HORIZONTAL_WHEEL
                        } else {
                            PointerFlags::VERTICAL_WHEEL
                        };
                        let neg = if delta < 0 { PointerFlags::WHEEL_NEGATIVE } else { PointerFlags::empty() };
                        let event = FastPathInputEvent::MouseEvent(MousePdu {
                            flags: wheel | neg,
                            number_of_wheel_rotation_units: delta,
                            x_position: x,
                            y_position: y,
                        });
                        send_input(&mut active_stage, &mut image, &mut framed, &[event]).await?;
                    }
                    RdpClientMsg::KeyDown { code, extended } => {
                        let mut flags = ironrdp::pdu::input::fast_path::KeyboardFlags::empty();
                        if extended { flags |= ironrdp::pdu::input::fast_path::KeyboardFlags::EXTENDED; }
                        let event = FastPathInputEvent::KeyboardEvent(flags, code as u8);
                        send_input(&mut active_stage, &mut image, &mut framed, &[event]).await?;
                    }
                    RdpClientMsg::KeyUp { code, extended } => {
                        let mut flags = ironrdp::pdu::input::fast_path::KeyboardFlags::RELEASE;
                        if extended { flags |= ironrdp::pdu::input::fast_path::KeyboardFlags::EXTENDED; }
                        let event = FastPathInputEvent::KeyboardEvent(flags, code as u8);
                        send_input(&mut active_stage, &mut image, &mut framed, &[event]).await?;
                    }
                    RdpClientMsg::Resize { .. } => {
                        // RDP resize requires reconnect; not supported in v1
                    }
                }
            }
            _ = idle_timer.tick() => {
                if tokio::time::Instant::now() > idle_deadline {
                    let _ = tx.send(error(RdpErrorCode::Timeout, "idle timeout")).await;
                    return Ok(());
                }
            }
        }
    }
}

async fn send_input<S>(
    active_stage: &mut ironrdp::session::ActiveStage,
    image: &mut DecodedImage,
    framed: &mut Framed<S>,
    events: &[FastPathInputEvent],
) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
where
    S: ironrdp_async::FramedRead + ironrdp_async::FramedWrite,
{
    let outputs = active_stage.process_fastpath_input(image, events)
        .map_err(|e| format!("RDP input: {e}"))?;
    for output in outputs {
        if let ActiveStageOutput::ResponseFrame(frame) = output {
            framed.write_all(&frame).await
                .map_err(|e| format!("RDP write: {e}"))?;
        }
    }
    Ok(())
}
