// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { api } from "./api";
import { saveBlob } from "./saveBlob";

/** Trigger a browser download of the current configuration as an encrypted
 *  restore file, sealed with the password the admin typed. Shared by the
 *  single-node update card and the cluster-update flow so an admin always walks
 *  away from an update with a restore file in hand, whichever path they took. */
export async function downloadRestore(password: string): Promise<void> {
  const blob = await api.downloadBackup(password);
  const stamp = new Date().toISOString().slice(0, 10);
  saveBlob(blob, `justdns-restore-${stamp}.jdbak`);
}
