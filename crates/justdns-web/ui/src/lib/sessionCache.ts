/** Modulweite Daten-Caches, beim Abmelden oder Benutzerwechsel geleert. */
const resets = new Set<() => void>();

export function onSessionReset(reset: () => void): void {
  resets.add(reset);
}

export function resetSessionCaches(): void {
  for (const reset of resets) reset();
}
