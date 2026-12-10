// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

/** Signal an den Neustart-Hinweis: gleich nachsehen, ob jetzt ein Neustart
 *  aussteht. Wird nach jedem gespeicherten Einstellungswechsel gesendet, damit
 *  die Pille direkt nach dem Umlegen oben steht und nicht erst beim nächsten
 *  Takt. */
export const RESTART_CHECK_EVENT = "justdns:restart-check";

export function askRestartCheck(): void {
  window.dispatchEvent(new Event(RESTART_CHECK_EVENT));
}
