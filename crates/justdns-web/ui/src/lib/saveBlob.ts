// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

/** Trigger a browser download of `blob` as `filename`. */
export function saveBlob(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.style.display = "none";
  document.body.appendChild(anchor);
  anchor.click();
  // Cleanup on a later task, never in the same tick as click(): the browser
  // reads the object URL asynchronously, an early revoke can cancel the
  // download silently.
  window.setTimeout(() => {
    anchor.remove();
    URL.revokeObjectURL(url);
  }, 40_000);
}
