# Alte Images einer Repository auswaehlen.
# Eingabe je Zeile: "Tag ID" (docker images --format '{{.Tag}} {{.ID}}').
# -v repo: Repository, cur: laufender Tag, keep: Vorgaenger (leer = hoechste
# Version unter cur, bei cur ohne Version die hoechste ueberhaupt).
# Ausgabe: zu loeschende Referenzen, mit Tag als repo:tag, ohne Tag als ID.

function valid(t) { return t ~ /^v[0-9]+\.[0-9]+\.[0-9]+(-rc[0-9]+)?$/ }

function key(t,   s, p, rc, at) {
  s = substr(t, 2)
  rc = 99999
  at = index(s, "-rc")
  if (at) {
    rc = substr(s, at + 3) + 0
    s = substr(s, 1, at - 1)
  }
  split(s, p, ".")
  return sprintf("k%05d%05d%05d%05d", p[1], p[2], p[3], rc)
}

function kept(t) { return t == cur || (keep != "" && t == keep) }

NF >= 2 {
  n++
  tag[n] = $1
  id[n] = $2
}

END {
  if (keep == "") {
    for (i = 1; i <= n; i++) {
      if (!valid(tag[i]) || tag[i] == cur) continue
      if (valid(cur) && key(tag[i]) >= key(cur)) continue
      if (keep == "" || key(tag[i]) > key(keep)) keep = tag[i]
    }
  }
  # Ohne Tag nur, wenn die ID nirgends einen Tag hat: sonst regelt das der Tag.
  for (i = 1; i <= n; i++) if (tag[i] != "<none>") held[id[i]] = 1
  for (i = 1; i <= n; i++) {
    if (kept(tag[i])) continue
    if (tag[i] == "<none>") {
      if (!(id[i] in held) && !(id[i] in gone)) {
        print id[i]
        gone[id[i]] = 1
      }
    } else {
      print repo ":" tag[i]
    }
  }
}
