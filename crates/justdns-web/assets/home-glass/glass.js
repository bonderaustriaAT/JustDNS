(function () {
'use strict';
var D = JSON.parse(document.getElementById('jh-data').textContent);
var EDIT = D.mode === 'edit';
var T = {
  de: {
    morning: 'Guten Morgen', day: 'Guten Tag', evening: 'Guten Abend', night: 'Gute Nacht',
    search: 'Dienst suchen oder / drücken', searchLabel: 'Dienste durchsuchen',
    pill: function (up, all, down) { return '<b>' + up + ' von ' + all + '</b> geprüften Diensten erreichbar' + (down ? ', ' + down + ' offline' : ''); },
    pillMany: function (up, all, n) { return '<b>' + up + ' von ' + all + '</b> geprüften Diensten erreichbar, ' + n + ' offline'; },
    noCheck: 'Bei keinem Dienst ist die Erreichbarkeit eingeschaltet',
    allUp: 'alle erreichbar', oneUp: 'erreichbar', someUp: function (u, n) { return u + ' von ' + n + ' erreichbar'; },
    elements: function (n) { return n === 1 ? '1 Dienst' : n + ' Dienste'; },
    offline: 'offline', reachable: 'erreichbar', notReachable: 'nicht erreichbar', since: 'seit',
    nothing: 'Nichts gefunden', escClears: 'Esc leert die Suche.',
    blank: 'Hier ist noch nichts. Ein Admin kann die Seite in JustDNS gestalten.',
    hint: 'Halten und ziehen ordnet Dienste, Gruppen und das Dock, Gruppen rasten frei auf dem Raster ein. Die Ecke unten rechts ändert die Breite. Antippen öffnet Größe, Name und Prüfung. Gruppennamen direkt im Titel ändern.',
    add: 'Hinzufügen', group: 'Gruppe', style: 'Hintergrund und Stil', preview: 'Vorschau', done: 'Fertig', saving: 'Speichert …',
    edit: 'Bearbeiten', cancel: 'Abbrechen', unsaved: 'Nicht gespeichert', leave: 'Änderungen verwerfen?',
    resize: 'Breite ziehen', dropHere: 'Dienste hierher ziehen', addGroup: 'Gruppe hinzufügen', newGroup: 'Neue Gruppe', noName: 'Ohne Namen',
    dockCount: function (n, m) { return 'Dock, ' + n + ' von ' + m; }, dockFull: function (m) { return 'Das Dock hat Platz für ' + m + ' Dienste.'; },
    removeOut: 'Entfernen', remove: function (n) { return n + ' entfernen'; }, removeDock: function (n) { return n + ' aus dem Dock nehmen'; },
    removedDock: function (n) { return n + ' aus dem Dock genommen'; }, removed: function (n) { return n + ' entfernt'; },
    removedGroup: function (n) { return 'Gruppe ' + n + ' entfernt'; }, removeGroup: function (n) { return 'Gruppe ' + n + ' entfernen'; },
    added: function (n) { return n + ' hinzugefügt'; }, undo: 'Rückgängig', close: 'Schließen',
    editItem: function (n) { return n + ' bearbeiten'; }, size: 'Größe', small: 'Klein', medium: 'Mittel', large: 'Groß',
    check: 'Erreichbarkeit prüfen', checkInfo: 'JustDNS prüft den Dienst jede Minute und zeigt online oder offline mit Antwortzeit.',
    checkOff: 'Aus. Die Kachel zeigt kein Statuszeichen.', checkWait: 'Wird beim nächsten Durchlauf geprüft.',
    upMs: function (ms) { return 'Erreichbar, ' + ms + ' ms'; }, downSince: function (t) { return 'Antwortet nicht' + (t ? ' seit ' + t : ''); },
    name: 'Name', address: 'Adresse', line: 'Zeile', symbol: 'Symbol', color: 'Farbe', own: 'Eigenes',
    inDock: 'Im Dock', taken: function (n, m) { return n + ' von ' + m + ' belegt'; }, delItem: 'Von der Seite entfernen',
    services: 'Dienste', found: 'Gefunden in deinem Netz', foundInfo: 'Eigene DNS-Rewrites, die noch auf keiner Seite stehen.',
    foundNone: 'Alles Gefundene ist schon auf einer Seite.', foundTag: 'im Netz gefunden',
    ownAddr: 'Eigene Adresse', ownPh: 'zum Beispiel nas.justdns:5000', addTo: 'Hinzufügen zu', orDrag: 'oder in eine Gruppe ziehen',
    bg: 'Hintergrund', bgInfo: 'Tagsüber hell, nachts mit Sternen.', photo: 'Eigenes Foto', glass: 'Glas', blur: 'Unschärfe', opacity: 'Deckkraft',
    theme: 'Hell oder dunkel', tAuto: 'Wie das Gerät', tTime: 'Nach Uhrzeit', tLight: 'Hell', tDark: 'Dunkel', timeInfo: 'Nach Uhrzeit: ab 19 Uhr Nacht, ab 7 Uhr Tag.',
    checksAll: 'Erreichbarkeit', checksPage: 'Erreichbarkeit prüfen', checksPageInfo: 'Aus: JustDNS prüft keinen Dienst dieser Seite und zeigt keine Statuszeichen.',
    checksPageOff: 'Für die ganze Seite ausgeschaltet (Hintergrund und Stil).',
    bgs: { berge: 'Berge', see: 'See', duenen: 'Dünen', wald: 'Wald', ruhig: 'Ruhig' },
    uploadIcon: 'Eigenes Bild', iconBad: 'Bild konnte nicht gelesen werden.', iconTooBig: 'Bild ist zu groß.',
    photoSwap: 'Foto austauschen', photoClear: 'Foto entfernen', photoGone: 'Foto entfernt',
    photoBad: 'Das Foto konnte nicht gelesen werden.', saveFail: 'Speichern fehlgeschlagen', saved: 'Gespeichert',
    needGroup: 'Lege zuerst eine Gruppe an.', badUrl: 'Adresse prüfen', logout: 'Abmelden', made: 'JustHome von JustDNS',
    gallery: 'Galerie', editBar: 'Bearbeiten', dockLabel: 'Lieblingsdienste',
  },
  en: {
    morning: 'Good morning', day: 'Good afternoon', evening: 'Good evening', night: 'Good night',
    search: 'Search services or press /', searchLabel: 'Search services',
    pill: function (up, all, down) { return '<b>' + up + ' of ' + all + '</b> checked services reachable' + (down ? ', ' + down + ' offline' : ''); },
    pillMany: function (up, all, n) { return '<b>' + up + ' of ' + all + '</b> checked services reachable, ' + n + ' offline'; },
    noCheck: 'No service has the reachability check turned on',
    allUp: 'all reachable', oneUp: 'reachable', someUp: function (u, n) { return u + ' of ' + n + ' reachable'; },
    elements: function (n) { return n === 1 ? '1 service' : n + ' services'; },
    offline: 'offline', reachable: 'reachable', notReachable: 'not reachable', since: 'since',
    nothing: 'Nothing found', escClears: 'Esc clears the search.',
    blank: 'Nothing here yet. An admin can design this page in JustDNS.',
    hint: 'Hold and drag to arrange services, groups and the dock, groups snap anywhere on the grid. The bottom right corner changes the width. Tap a tile for size, name and check. Rename groups right in the title.',
    add: 'Add', group: 'Group', style: 'Background and style', preview: 'Preview', done: 'Done', saving: 'Saving …',
    edit: 'Edit', cancel: 'Cancel', unsaved: 'Not saved', leave: 'Discard changes?',
    resize: 'Drag to resize', dropHere: 'Drag services here', addGroup: 'Add group', newGroup: 'New group', noName: 'Untitled',
    dockCount: function (n, m) { return 'Dock, ' + n + ' of ' + m; }, dockFull: function (m) { return 'The dock holds ' + m + ' services.'; },
    removeOut: 'Remove', remove: function (n) { return 'Remove ' + n; }, removeDock: function (n) { return 'Take ' + n + ' out of the dock'; },
    removedDock: function (n) { return n + ' taken out of the dock'; }, removed: function (n) { return n + ' removed'; },
    removedGroup: function (n) { return 'Group ' + n + ' removed'; }, removeGroup: function (n) { return 'Remove group ' + n; },
    added: function (n) { return n + ' added'; }, undo: 'Undo', close: 'Close',
    editItem: function (n) { return 'Edit ' + n; }, size: 'Size', small: 'Small', medium: 'Medium', large: 'Large',
    check: 'Check reachability', checkInfo: 'JustDNS checks the service every minute and shows online or offline with response time.',
    checkOff: 'Off. The tile shows no status sign.', checkWait: 'Checked on the next run.',
    upMs: function (ms) { return 'Reachable, ' + ms + ' ms'; }, downSince: function (t) { return 'Not answering' + (t ? ' since ' + t : ''); },
    name: 'Name', address: 'Address', line: 'Line', symbol: 'Symbol', color: 'Color', own: 'Own',
    inDock: 'In the dock', taken: function (n, m) { return n + ' of ' + m + ' used'; }, delItem: 'Remove from the page',
    services: 'Services', found: 'Found in your network', foundInfo: 'Your own DNS rewrites that are on no page yet.',
    foundNone: 'Everything found is already on a page.', foundTag: 'found in your network',
    ownAddr: 'Own address', ownPh: 'for example nas.justdns:5000', addTo: 'Add to', orDrag: 'or drag into a group',
    bg: 'Background', bgInfo: 'Light by day, with stars at night.', photo: 'Own photo', glass: 'Glass', blur: 'Blur', opacity: 'Opacity',
    theme: 'Light or dark', tAuto: 'Like the device', tTime: 'By time of day', tLight: 'Light', tDark: 'Dark', timeInfo: 'By time of day: night from 7 pm, day from 7 am.',
    checksAll: 'Reachability', checksPage: 'Check reachability', checksPageInfo: 'Off: JustDNS checks no service on this page and shows no status signs.',
    checksPageOff: 'Turned off for the whole page (background and style).',
    bgs: { berge: 'Mountains', see: 'Lake', duenen: 'Dunes', wald: 'Forest', ruhig: 'Calm' },
    uploadIcon: 'Own image', iconBad: 'Image could not be read.', iconTooBig: 'Image is too large.',
    photoSwap: 'Replace photo', photoClear: 'Remove photo', photoGone: 'Photo removed',
    photoBad: 'The photo could not be read.', saveFail: 'Saving failed', saved: 'Saved',
    needGroup: 'Add a group first.', badUrl: 'Check the address', logout: 'Sign out', made: 'JustHome by JustDNS',
    gallery: 'Gallery', editBar: 'Edit', dockLabel: 'Favourite services',
  }
};
var L = T[D.lang] || T.de;
var MAX_DOCK = 6;
var COLORS = ['green', 'blue', 'violet', 'amber', 'rose', 'slate'];
var BGS = ['berge', 'see', 'duenen', 'wald', 'ruhig'];
var SYM = D.symbols || {};
var P = {
  plus: '<path d="M12 5v14M5 12h14"/>', minus: '<path d="M6 12h12"/>',
  x: '<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>',
  grip: '<circle cx="9" cy="6" r=".9"/><circle cx="15" cy="6" r=".9"/><circle cx="9" cy="12" r=".9"/><circle cx="15" cy="12" r=".9"/><circle cx="9" cy="18" r=".9"/><circle cx="15" cy="18" r=".9"/>',
  layers: '<path d="M12 4l8.5 4.5L12 13 3.5 8.5z"/><path d="M3.5 12.5 12 17l8.5-4.5M3.5 16.5 12 21l8.5-4.5"/>',
  palette: '<path d="M12 3.5a8.5 8.5 0 0 0 0 17c1.2 0 1.8-.8 1.8-1.7 0-1.3-1-1.6-1-2.8 0-1 .8-1.6 1.8-1.6h2.2a3.7 3.7 0 0 0 3.7-3.7C20.5 6.9 16.7 3.5 12 3.5z"/><circle cx="8" cy="11" r=".9"/><circle cx="10.5" cy="7.5" r=".9"/><circle cx="14.8" cy="7.8" r=".9"/>',
  sliders: '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>',
  eye: '<path d="M2.8 12S6 5.5 12 5.5 21.2 12 21.2 12 18 18.5 12 18.5 2.8 12 2.8 12z"/><circle cx="12" cy="12" r="2.8"/>',
  trash: '<path d="M5 7h14M10 7V5h4v2M7 7l1 12.5h8L17 7"/>',
  photo: '<rect x="3.5" y="5" width="17" height="14" rx="2"/><path d="M3.5 15.5l5-4.5 4.5 4 3-2.5 4.5 3.5"/>',
  upload: '<path d="M12 16V4M7 9l5-5 5 5M4 16v3a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-3"/>',
  search: '<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.3-4.3"/>',
  back: '<path d="M14.5 6l-6 6 6 6"/>',
  globe: '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.5 2.6 3.7 5.4 3.7 8.5s-1.2 5.9-3.7 8.5c-2.5-2.6-3.7-5.4-3.7-8.5S9.5 6.1 12 3.5z"/>'
};
function svg(inner, cls) { return '<svg class="' + (cls || 'ic') + '" viewBox="0 0 24 24" aria-hidden="true">' + inner + '</svg>'; }
function ui(n) { return svg(P[n] || ''); }
function sig(s, pulse) { return '<svg class="sig ' + s + '" viewBox="0 0 14 14" aria-hidden="true">' + (pulse && s === 'up' ? '<circle class="pulse" cx="7" cy="7" r="5.6"/>' : '') + '<circle cx="7" cy="7" r="5.6"/><circle class="core" cx="7" cy="7" r="2.1"/></svg>'; }
function esc(s) { return String(s == null ? '' : s).replace(/[&<>"']/g, function (c) { return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]; }); }
var RM = matchMedia('(prefers-reduced-motion: reduce)');
var mq = matchMedia('(prefers-color-scheme: dark)');
var $ = function (id) { return document.getElementById(id); };
function el(h) { var t = document.createElement('template'); t.innerHTML = h.trim(); return t.content.firstElementChild; }
function rid(p) { return p + '-' + Math.random().toString(36).slice(2, 10); }

/* Daten */
var portal = D.portal;
var style = Object.assign({ background: 'berge', photo: '', blur: 28, opacity: 56, theme: 'auto', checks: true }, portal.style || {});
var ITEMS = {};
var state = { groups: [], dock: [] };
portal.sections.forEach(function (s) {
  state.groups.push({ id: s.id, title: s.title, layout: s.layout || null, items: s.entries.map(function (e) { ITEMS[e.id] = Object.assign({ size: 'm', check: true }, e); return e.id; }) });
});
state.dock = (portal.dock || []).filter(function (id) { return ITEMS[id]; });
var statuses = D.statuses || {};
var dirty = false, editing = EDIT, openTab = 'dienste', selId = null, menu = null, suggestions = D.suggestions || [];

/* Darstellung */
function tint(it) { return COLORS.indexOf(it.icon && it.icon.color) >= 0 ? it.icon.color : 'slate'; }
function glyph(it) {
  var i = it.icon || {}, inner;
  if (i.kind === 'brand' && i.value) inner = '<svg class="ic br" viewBox="0 0 24 24" aria-hidden="true"><path d="' + esc(i.value) + '"/></svg>';
  else if (i.kind === 'emoji' && i.value) inner = '<span class="em">' + esc(i.value) + '</span>';
  else if (i.kind === 'letter' && i.value) inner = '<span class="le">' + esc(i.value) + '</span>';
  else if (i.kind === 'image' && /^data:image\/(png|jpeg|webp);base64,/.test(i.value || '')) inner = '<img alt="" src="' + esc(i.value) + '">';
  else inner = svg(SYM[i.name] || SYM.globe || P.globe);
  return '<span class="glyph t-' + tint(it) + '">' + inner + '</span>';
}
function shortUrl(u) { return String(u || '').replace(/^https?:\/\//, '').replace(/\/$/, ''); }
function checked(it) { return !!(it && it.check && style.checks); }
function st(it) {
  if (!checked(it)) return null;
  var s = statuses[it.id];
  if (!s || s.state === 'unknown') return { k: 'unk' };
  return s.state === 'up' ? { k: 'up', ms: s.latencyMs } : { k: 'down', since: s.since };
}
function hm(ms) { if (!ms) return ''; var d = new Date(ms); return ('0' + d.getHours()).slice(-2) + ':' + ('0' + d.getMinutes()).slice(-2); }
function msHTML(it, withText) {
  var s = st(it); if (!s) return '';
  var txt = s.k === 'up' ? (s.ms != null ? s.ms + ' ms' : L.reachable) : s.k === 'down' ? L.offline : '';
  return '<span class="ms">' + sig(s.k) + (withText && txt ? '<span class="num">' + txt + '</span>' : '') + '</span>';
}
function label(it) {
  var s = st(it), t = it.title;
  if (!s || s.k === 'unk') return t;
  return t + ', ' + (s.k === 'up' ? L.reachable + (s.ms != null ? ', ' + s.ms + ' ms' : '') : L.notReachable);
}
function inner(it) {
  var G = glyph(it), nm = '<span class="nm">' + esc(it.title) + '</span>', ds = it.description ? '<span class="ds">' + esc(it.description) + '</span>' : '';
  if (it.size === 's') return G + nm + msHTML(it, false);
  if (it.size === 'l') return '<span class="lt">' + G + '<span class="tx">' + nm + ds + '</span></span><span class="lb"><span class="mono">' + esc(shortUrl(it.url)) + '</span>' + msHTML(it, true) + '</span>';
  return G + '<span class="tx">' + nm + ds + '</span>' + msHTML(it, true);
}
function linkAttrs(it) { return editing ? 'href="#" draggable="false"' : 'href="' + esc(it.url) + '" target="_blank" rel="noopener noreferrer"'; }
function itemHTML(it) {
  var s = st(it);
  return '<div class="item sz-' + it.size + ' ' + (s ? s.k : 'nocheck') + '" data-id="' + esc(it.id) + '" data-drag="item"><a class="jig" ' + linkAttrs(it) + ' aria-label="' + esc(label(it)) + '">' + inner(it) + '</a>' +
    (EDIT ? '<button class="rm" type="button" aria-label="' + esc(L.remove(it.title)) + '">' + ui('minus') + '</button>' : '') + '</div>';
}
function summary(g) {
  var ch = g.items.map(function (id) { return ITEMS[id]; }).filter(checked);
  if (!ch.length) return L.elements(g.items.length);
  var down = ch.filter(function (it) { var s = st(it); return s && s.k === 'down'; }).length, up = ch.length - down;
  return down ? sig('down') + L.someUp(up, ch.length) : sig('up') + (ch.length === 1 ? L.oneUp : L.allUp);
}
function panelHTML(g) {
  return '<section class="panel" data-g="' + esc(g.id) + '"><div class="pglass gl"><header class="phd" data-drag="panel"><span class="grip">' + ui('grip') + '</span><h2' + (editing ? ' contenteditable="true"' : '') + ' spellcheck="false">' + esc(g.title) + '</h2><span class="cnt">' + summary(g) + '</span></header><div class="list" data-empty="' + esc(L.dropHere) + '">' +
    g.items.map(function (id) { return ITEMS[id] ? itemHTML(ITEMS[id]) : ''; }).join('') + '</div></div>' +
    (EDIT ? '<button class="rm prm" type="button" aria-label="' + esc(L.removeGroup(g.title)) + '">' + ui('minus') + '</button><span class="rsz" title="' + esc(L.resize) + '"></span>' : '') + '</section>';
}
function ditemHTML(id) {
  var it = ITEMS[id], s = st(it);
  return '<div class="ditem' + (s && s.k === 'down' ? ' down' : '') + '" data-id="' + esc(id) + '" data-drag="dock"><a class="jig" ' + linkAttrs(it) + ' aria-label="' + esc(label(it)) + '">' + glyph(it) + '</a><span class="lbl">' + esc(it.title) + '</span>' +
    (EDIT ? '<button class="rm" type="button" aria-label="' + esc(L.removeDock(it.title)) + '">' + ui('minus') + '</button>' : '') + '</div>';
}
function jitter(root) {
  if (!EDIT) return;
  (root || document).querySelectorAll('.item>.jig,.pglass,.ditem>.jig').forEach(function (e) { e.style.setProperty('--d', (-Math.random() * 0.5).toFixed(2) + 's'); });
}
var panelsEl, dockEl;

/* Raster: 12 Spalten, Zeilen in U px, Gruppen mit x/y/w, Hoehe aus Inhalt */
var COLS = 12, U = 8, GAP = 22, MINW = 3, lastLay = {};
function narrow() { return innerWidth <= 900 || !!(!editing && qEl && qEl.value.trim()); }
function byPos(gs) { return gs.slice().sort(function (a, b) { var la = a.layout, lb = b.layout; if (!la || !lb) return la ? -1 : lb ? 1 : 0; return la.y - lb.y || la.x - lb.x; }); }
function colW() { return (panelsEl.clientWidth - GAP * (COLS - 1)) / COLS; }
function fit(placed, x, w, h, y) {
  for (;;) {
    var hit = placed.filter(function (q) { return q.x < x + w && x < q.x + q.w && q.y < y + h && y < q.y + q.h; });
    if (!hit.length) return y;
    y = Math.max.apply(null, hit.map(function (q) { return q.y + q.h; }));
  }
}
function layoutPanels(mov) {
  var panels = Array.prototype.slice.call(panelsEl.querySelectorAll('.panel'));
  if (narrow()) {
    if (!drag) byPos(state.groups).forEach(function (g) { var p = panelsEl.querySelector('.panel[data-g="' + CSS.escape(g.id) + '"]'); if (p) panelsEl.appendChild(p); });
    panelsEl.classList.remove('grid'); panelsEl.style.height = ''; panels.forEach(function (p) { p.style.left = p.style.top = p.style.width = ''; p.removeAttribute('data-cols'); }); return; }
  panelsEl.classList.add('grid');
  var cw = colW(); panelsEl.style.setProperty('--cw', cw + 'px'); panelsEl.style.setProperty('--gap', GAP + 'px'); panelsEl.style.setProperty('--u', U + 'px');
  var all = panels.map(function (p) {
    var g = findGroup(p.dataset.g) || { id: p.dataset.g }, l = mov && mov.id === g.id ? mov : g.layout, w = Math.min(COLS, l ? l.w : 4);
    p.style.transition = 'none'; p.style.width = (w * cw + (w - 1) * GAP) + 'px'; p.dataset.cols = Math.max(1, Math.round(w / 4));
    return { p: p, id: g.id, l: l, w: w };
  });
  all.forEach(function (o) { o.h = Math.ceil((o.p.querySelector('.pglass').offsetHeight + GAP) / U); });
  all.forEach(function (o) { o.p.style.transition = ''; });
  var placed = [];
  if (mov) all.forEach(function (o) { if (o.id === mov.id) { o.x = mov.x; o.y = mov.y; placed.push(o); } });
  var rest = all.filter(function (o) { return !mov || o.id !== mov.id; });
  rest.filter(function (o) { return o.l; }).sort(function (a, b) { return a.l.y - b.l.y || a.l.x - b.l.x; }).forEach(function (o) {
    o.x = Math.min(o.l.x, COLS - o.w); o.y = fit(placed, o.x, o.w, o.h, o.l.y); placed.push(o);
  });
  rest.filter(function (o) { return !o.l; }).forEach(function (o) {
    var best = null; for (var x = 0; x + o.w <= COLS; x += 4) { var y = fit(placed, x, o.w, o.h, 0); if (!best || y < best.y) best = { x: x, y: y }; }
    o.x = best.x; o.y = best.y; placed.push(o);
  });
  var bottom = 0; lastLay = {};
  placed.forEach(function (o) {
    o.p.style.left = o.x * (cw + GAP) + 'px'; o.p.style.top = o.y * U + 'px';
    bottom = Math.max(bottom, o.y + o.h); lastLay[o.id] = { x: o.x, y: o.y, w: o.w };
  });
  panelsEl.style.height = (bottom * U + (editing ? 260 : 0)) + 'px';
  if (!mov && !drag) storeLayout();
}
var relay = 0, ro = 'ResizeObserver' in window ? new ResizeObserver(function () {
  if (relay || drag || rs) return;
  relay = requestAnimationFrame(function () { relay = 0; if (!drag && !rs) layoutPanels(); });
}) : null;
function watchPanels() { if (ro) { ro.disconnect(); panelsEl.querySelectorAll('.pglass').forEach(function (g) { ro.observe(g); }); } }
function storeLayout() { state.groups.forEach(function (g) { if (lastLay[g.id]) g.layout = lastLay[g.id]; }); }
function onPage(id) { return state.groups.some(function (g) { return g.items.indexOf(id) >= 0; }); }
function renderPanels() {
  panelsEl.innerHTML = byPos(state.groups).map(panelHTML).join('');
  $('addwrap').innerHTML = EDIT ? '<button class="addgrp" id="addgrp" type="button">' + ui('plus') + esc(L.addGroup) + '</button>' : '';
  jitter(panelsEl); layoutPanels(); storeLayout(); watchPanels();
  var blank = $('blank'); if (blank) blank.hidden = EDIT || state.groups.some(function (g) { return g.items.length; });
}
function renderDock() {
  state.dock = state.dock.filter(function (id) { return ITEMS[id] && onPage(id); });
  dockEl.innerHTML = state.dock.map(ditemHTML).join('') + (EDIT ? new Array(Math.max(0, MAX_DOCK - state.dock.length) + 1).join('<span class="dslot"></span>') : '');
  jitter(dockEl);
  document.querySelector('.page').classList.toggle('nodock', !state.dock.length && !editing);
  document.body.classList.toggle('nodock', !state.dock.length);
  updateCounts();
}
function updateCounts() {
  var ch = [];
  state.groups.forEach(function (g) { g.items.forEach(function (id) { var it = ITEMS[id]; if (checked(it)) ch.push(it); }); });
  var down = ch.filter(function (it) { var s = st(it); return s && s.k === 'down'; });
  var pill = $('pill');
  if (ch.length) { pill.hidden = false; pill.innerHTML = sig(down.length ? 'down' : 'up', !down.length) + '<span>' + (down.length > 1 ? L.pillMany(ch.length - down.length, ch.length, down.length) : L.pill(ch.length - down.length, ch.length, down.length ? esc(down[0].title) : '')) + '</span>'; }
  else if (editing && style.checks) { pill.hidden = false; pill.innerHTML = '<span>' + esc(L.noCheck) + '</span>'; }
  else pill.hidden = true;
  var dc = $('dcount'); if (dc) dc.textContent = L.dockCount(state.dock.length, MAX_DOCK);
  document.querySelectorAll('.panel').forEach(function (p) { var g = findGroup(p.dataset.g); if (g) p.querySelector('.cnt').innerHTML = summary(g); });
}
function findGroup(id) { for (var i = 0; i < state.groups.length; i++) if (state.groups[i].id === id) return state.groups[i]; return null; }
function renderAll() { document.body.classList.toggle('editing', editing); renderPanels(); renderDock(); applySearch(); }
function refreshStatus() {
  document.querySelectorAll('.item').forEach(function (n) { var it = ITEMS[n.dataset.id]; if (!it || n.classList.contains('ph')) return; var s = st(it); n.classList.remove('up', 'down', 'unk', 'nocheck'); n.classList.add(s ? s.k : 'nocheck'); var j = n.querySelector('.jig'); j.innerHTML = inner(it); j.setAttribute('aria-label', label(it)); });
  document.querySelectorAll('.ditem').forEach(function (n) { var it = ITEMS[n.dataset.id]; if (!it) return; var s = st(it); n.classList.toggle('down', !!(s && s.k === 'down')); });
  updateCounts();
}

/* Hintergrund */
var uid = 0;
function rng(seed) { var x = seed; return function () { return ((x = (x * 16807) % 2147483647) / 2147483647); }; }
var STARS = '<g class="stars">' + [[120, 90, 1.2], [300, 160, .9], [460, 60, 1.4], [610, 210, .8], [760, 110, 1.1], [900, 40, .9], [1040, 170, 1.3], [1180, 80, .8], [1330, 140, 1.2], [1480, 60, .9], [210, 280, .7], [1400, 290, .8], [980, 300, .6], [540, 330, .7]].map(function (s) { return '<circle cx="' + s[0] + '" cy="' + s[1] + '" r="' + s[2] + '"/>'; }).join('') + '</g>';
function trees(base, minH, maxH, seed, cls) { var r = rng(seed), d = 'M-40 1000L-40 ' + base, x = -40; while (x < 1640) { var w = 16 + r() * 22, h = minH + r() * (maxH - minH); d += 'L' + (x + w / 2).toFixed(1) + ' ' + (base - h).toFixed(1) + 'L' + (x + w).toFixed(1) + ' ' + (base - r() * 8).toFixed(1); x += w; } return '<path class="' + cls + '" d="' + d + 'L1640 1000Z"/>'; }
function bgSVG(k) {
  var u = 'g' + (++uid);
  var defs = '<defs><linearGradient id="s' + u + '" x1="0" y1="0" x2="0" y2="1"><stop offset="0" class="s1"/><stop offset="1" class="s2"/></linearGradient><linearGradient id="h' + u + '" x1="0" y1="0" x2="0" y2="1"><stop offset="0" class="s2" stop-opacity="0"/><stop offset="1" class="s2" stop-opacity=".7"/></linearGradient><radialGradient id="o' + u + '"><stop offset="0" class="ss"/><stop offset=".25" class="ss" stop-opacity=".9"/><stop offset="1" class="ss" stop-opacity="0"/></radialGradient></defs>';
  var sky = '<rect width="1600" height="1000" fill="url(#s' + u + ')"/>';
  function sun(x, y, r) { return '<circle cx="' + x + '" cy="' + y + '" r="' + r * 4.6 + '" fill="url(#o' + u + ')" class="glow"/><circle class="fs" cx="' + x + '" cy="' + y + '" r="' + r + '"/>'; }
  var b = '';
  if (k === 'berge') b = STARS + sun(1180, 330, 34) + '<path class="f1" d="M-60 560C120 500 220 470 330 520C420 560 480 450 600 430C720 410 760 520 880 500C1000 480 1060 400 1180 420C1300 440 1380 520 1500 500C1580 488 1640 470 1680 480V1000H-60Z"/><rect y="430" width="1600" height="200" fill="url(#h' + u + ')"/><path class="f2" d="M-40 640C80 600 180 560 300 590C420 620 520 560 640 548C760 536 820 610 960 600C1100 590 1160 540 1290 560C1420 580 1500 640 1640 620V1000H-40Z"/><path class="f3" d="M-40 730C100 690 230 700 360 720C500 742 600 680 740 676C900 672 980 740 1120 736C1260 732 1380 690 1640 712V1000H-40Z"/><path class="f4" d="M-40 830C160 800 300 820 460 840C640 862 780 812 960 818C1140 824 1300 860 1640 830V1000H-40Z"/>';
  if (k === 'see') b = STARS + sun(800, 380, 30) + '<path class="f1" d="M-40 540C160 500 300 470 460 500C600 526 700 480 860 470C1040 458 1160 510 1320 500C1460 492 1560 510 1640 520V600H-40Z"/><path class="f2" d="M-40 560C200 530 380 548 560 540C760 530 900 552 1100 546C1300 540 1460 556 1640 552V600H-40Z"/><rect class="f3" y="580" width="1600" height="420"/>' + [0, 1, 2, 3, 4, 5, 6].map(function (i) { return '<ellipse class="fs" cx="800" cy="' + (600 + i * 26) + '" rx="' + (70 - i * 8) + '" ry="3" opacity="' + (.55 - i * .06).toFixed(2) + '"/>'; }).join('') + [[200, 640, 260], [1100, 690, 300], [420, 760, 220], [1250, 800, 180]].map(function (a) { return '<rect class="fk" x="' + a[0] + '" y="' + a[1] + '" width="' + a[2] + '" height="2" rx="1" opacity=".35"/>'; }).join('') + '<path class="f4" d="M-40 820C120 790 260 800 380 840C460 868 500 920 520 1000H-40Z"/><path class="f4" d="M1640 760C1500 770 1380 800 1300 850C1240 890 1220 950 1210 1000H1640Z"/>';
  if (k === 'duenen') b = STARS + sun(1180, 330, 56) + '<path class="f1" d="M-40 600C200 540 420 520 640 560C860 600 1040 520 1280 530C1440 536 1560 570 1640 590V1000H-40Z"/><path class="f2" d="M-40 720C220 640 460 650 700 700C900 742 1080 660 1300 650C1460 644 1580 690 1640 710V1000H-40Z"/><path class="f3" d="M1300 650C1200 720 1000 800 860 1000H1640V710C1580 690 1460 644 1300 650Z"/><path class="f3" d="M700 700C640 760 560 860 520 1000H-40V760C140 720 420 650 700 700Z" opacity=".55"/><path class="f4" d="M-40 880C200 820 420 840 640 880C860 920 1100 862 1640 890V1000H-40Z"/>';
  if (k === 'wald') b = STARS + sun(420, 300, 28) + '<path class="f1" d="M-40 560C140 520 300 470 460 500C620 530 760 450 920 460C1080 470 1220 520 1380 500C1500 486 1580 500 1640 510V1000H-40Z"/><rect y="470" width="1600" height="200" fill="url(#h' + u + ')"/>' + trees(660, 24, 64, 7, 'f2') + trees(780, 44, 110, 19, 'f3') + trees(920, 70, 170, 31, 'f4');
  if (k === 'ruhig') b = '<circle class="fs" cx="1300" cy="120" r="520" opacity=".22"/>';
  return '<svg viewBox="0 0 1600 1000" preserveAspectRatio="xMidYMax slice" aria-hidden="true">' + defs + sky + b + '</svg>';
}
function applyBg() {
  var bg = style.background === 'foto' && style.photo ? 'foto' : (BGS.indexOf(style.background) >= 0 ? style.background : 'berge');
  BGS.concat('foto').forEach(function (k) { document.body.classList.remove('pal-' + k); });
  document.body.classList.add('pal-' + bg);
  var host = $('bg');
  if (bg === 'foto') { host.innerHTML = '<div class="bgfoto"></div>'; host.firstChild.style.backgroundImage = 'url("' + style.photo + '")'; }
  else host.innerHTML = bgSVG(bg);
}
function applyGlass() {
  document.documentElement.style.setProperty('--blur', style.blur + 'px');
  document.documentElement.style.setProperty('--ga', String(style.opacity / 100));
}
function effTheme() {
  if (style.theme === 'light' || style.theme === 'dark') return style.theme;
  if (style.theme === 'zeit') { var h = new Date().getHours(); return h >= 19 || h < 7 ? 'dark' : 'light'; }
  return mq.matches ? 'dark' : 'light';
}
function applyTheme() { document.documentElement.dataset.theme = effTheme(); }
mq.addEventListener('change', applyTheme);

/* Uhr */
function greet(d) { var h = d.getHours(); return h < 5 ? L.night : h < 11 ? L.morning : h < 18 ? L.day : h < 23 ? L.evening : L.night; }
var tf = new Intl.DateTimeFormat(D.lang === 'en' ? 'en-GB' : 'de-AT', { hour: '2-digit', minute: '2-digit' });
var df = new Intl.DateTimeFormat(D.lang === 'en' ? 'en-GB' : 'de-AT', { weekday: 'long', day: 'numeric', month: 'long' });
function tick() {
  var d = new Date();
  $('time').textContent = tf.format(d);
  $('greet').textContent = greet(d) + (D.user ? ', ' + D.user : '') + '.';
  $('date').textContent = df.format(d);
  if (style.theme === 'zeit') applyTheme();
}

/* Suche */
var qEl;
function applySearch() {
  if (!qEl) return;
  var v = editing ? '' : qEl.value.trim().toLowerCase(), n = 0;
  panelsEl.querySelectorAll('.item').forEach(function (i) { var it = ITEMS[i.dataset.id]; var hit = !v || (it && (it.title + ' ' + (it.description || '') + ' ' + it.url).toLowerCase().indexOf(v) >= 0); i.hidden = !hit; if (hit) n++; });
  panelsEl.querySelectorAll('.panel').forEach(function (p) { p.hidden = !!v && !p.querySelector('.item:not([hidden])'); });
  $('empty').hidden = !(v && !n);
  layoutPanels();
}

addEventListener('resize', function () { if (!drag && !rs) layoutPanels(); });

/* Status */
function poll() {
  if (!D.statusUrl) return;
  fetch(D.statusUrl, { cache: 'no-store', credentials: 'same-origin' }).then(function (r) { return r.ok ? r.json() : null; }).then(function (d) {
    if (!d) return; statuses = d.entries || d; if (!drag) refreshStatus();
  }).catch(function () {});
}

/* Seite aufbauen */
function shell() {
  var h = '';
  if (EDIT) {
    h += '<header class="ebar glhi" aria-label="' + esc(L.editBar) + '">' +
      '<button type="button" id="b-add">' + ui('plus') + '<span class="lbl">' + esc(L.add) + '</span></button>' +
      '<button type="button" id="b-grp">' + ui('layers') + '<span class="lbl">' + esc(L.group) + '</span></button>' +
      '<button type="button" id="b-style">' + ui('palette') + '<span class="lbl">' + esc(L.style) + '</span></button>' +
      '<button type="button" id="b-prev">' + ui('eye') + '<span class="lbl">' + esc(L.preview) + '</span></button>' +
      '<span class="sep"></span><button type="button" id="b-cancel"><span>' + esc(L.cancel) + '</span></button>' +
      '<button type="button" class="done" id="b-done">' + esc(L.done) + '</button></header>' +
      '<div class="topbtns"><button type="button" class="topbtn gl" id="b-edit">' + ui('sliders') + '<span class="lbl">' + esc(L.edit) + '</span></button></div>' +
      '<div class="unsaved gl" id="unsaved">' + esc(L.unsaved) + '</div>';
  }
  h += '<div class="page"><header class="hero"><div class="t num" id="time"></div><p class="g"><span id="greet"></span><span class="dt" id="date"></span></p><div class="pill gl" id="pill" role="status"></div></header>' +
    '<label class="search"><span class="sr">' + esc(L.searchLabel) + '</span>' + ui('search') + '<input id="q" class="glhi" type="search" placeholder="' + esc(L.search) + '" autocomplete="off"></label>' +
    (EDIT ? '<p class="hint gl">' + esc(L.hint) + '</p>' : '') +
    '<main class="panels" id="panels"></main><div class="addwrap" id="addwrap"></div>' +
    '<div class="empty" id="empty" hidden><b>' + esc(L.nothing) + '</b>' + esc(L.escClears) + '</div>' +
    '<p class="blank gl" id="blank" hidden>' + esc(L.blank) + '</p>' +
    (EDIT ? '' : '<p class="foot">' + esc(L.made) + (D.user ? ' · <form method="post" action="/logout"><button type="submit">' + esc(L.logout) + '</button></form>' : '') + '</p>') +
    '</div><div class="dockwrap">' + (EDIT ? '<span class="dcount gl" id="dcount"></span>' : '') + '<nav class="dock gl" id="dock" aria-label="' + esc(L.dockLabel) + '"></nav></div>';
  if (EDIT) {
    h += '<section class="sheet glhi" id="sheet" role="dialog" aria-label="' + esc(L.gallery) + '"><div class="grab"></div><div class="sh"><div class="tabs" role="tablist" id="tabs">' +
      '<button type="button" role="tab" data-tab="dienste" aria-selected="true">' + esc(L.services) + '</button><button type="button" role="tab" data-tab="stil" aria-selected="false">' + esc(L.style) + '</button></div>' +
      '<button type="button" class="xbtn" id="s-close" aria-label="' + esc(L.close) + '">' + ui('x') + '</button></div><div class="sbody" id="sbody"></div></section>' +
      '<div class="toast glhi" id="toast" role="status"><span id="toast-t"></span><button type="button" id="toast-u">' + esc(L.undo) + '</button></div>' +
      '<input type="file" id="file" accept="image/png,image/jpeg,image/webp" hidden>' +
      '<input type="file" id="iconfile" accept="image/png,image/jpeg,image/webp" hidden>';
  }
  var root = $('app'); root.innerHTML = h;
  panelsEl = $('panels'); dockEl = $('dock'); qEl = $('q');
}

shell();
applyTheme(); applyGlass(); applyBg(); renderAll(); tick();
setInterval(tick, 1000);
poll(); setInterval(poll, EDIT ? 15000 : 30000);

qEl.addEventListener('input', applySearch);
qEl.addEventListener('keydown', function (e) {
  if (e.key === 'Escape') { qEl.value = ''; applySearch(); qEl.blur(); }
  if (e.key === 'Enter') { var f = panelsEl.querySelector('.item:not([hidden]) .jig'); if (f) { if (editing) f.focus(); else window.open(f.href, '_blank', 'noopener'); } }
});
document.addEventListener('keydown', function (e) {
  if (e.key === '/' && !editing && document.activeElement !== qEl && !/INPUT|TEXTAREA/.test(document.activeElement.tagName) && !document.activeElement.isContentEditable) { e.preventDefault(); qEl.focus(); }
});

var drag = null;
if (!EDIT) return;

/* ---------------- Bearbeiten ---------------- */
function markDirty() { dirty = true; $('unsaved').classList.add('on'); }
function flip(fn) {
  if (RM.matches) { fn(); return; }
  var els = Array.prototype.slice.call(document.querySelectorAll('.item,.panel,.ditem,.addgrp'));
  var first = new Map(els.map(function (e) { return [e, e.getBoundingClientRect()]; }));
  fn();
  els.forEach(function (e) {
    if (!e.isConnected) return; var a = first.get(e), b = e.getBoundingClientRect(), dx = a.left - b.left, dy = a.top - b.top;
    if (Math.abs(dx) < 1 && Math.abs(dy) < 1) return;
    e.style.transition = 'none'; e.style.transform = 'translate(' + dx + 'px,' + dy + 'px)'; void e.offsetWidth;
    e.style.transition = 'transform .34s cubic-bezier(.22,1,.36,1)'; e.style.transform = '';
    setTimeout(function () { e.style.transition = ''; }, 360);
  });
}
function commit() {
  state.groups = Array.prototype.map.call(panelsEl.querySelectorAll('.panel'), function (p) {
    var old = findGroup(p.dataset.g);
    return { id: p.dataset.g, title: p.querySelector('h2').textContent.trim(), layout: old ? old.layout : null, items: Array.prototype.map.call(p.querySelectorAll('.list>.item'), function (i) { return i.dataset.id; }) };
  });
  state.dock = Array.prototype.map.call(dockEl.querySelectorAll('.ditem:not(.leaving):not(.ph-new)'), function (d) { return d.dataset.id; });
  var slots = dockEl.querySelectorAll('.dslot'), want = Math.max(0, MAX_DOCK - state.dock.length);
  if (slots.length !== want) { slots.forEach(function (s) { s.remove(); }); dockEl.insertAdjacentHTML('beforeend', new Array(want + 1).join('<span class="dslot"></span>')); }
  if (narrow()) {
    var slots = byPos(state.groups).map(function (g) { return g.layout; });
    if (slots.every(Boolean)) state.groups.forEach(function (g, i) { g.layout = { x: slots[i].x, y: slots[i].y, w: g.layout.w }; });
  }
  layoutPanels(); storeLayout(); markDirty(); updateCounts();
}
function snapshot() { return JSON.stringify({ state: state, ITEMS: ITEMS, style: style }); }
function restore(s) { var o = JSON.parse(s); state = o.state; ITEMS = o.ITEMS; style = o.style; applyGlass(); applyBg(); applyTheme(); markDirty(); renderAll(); refreshSheet(); }

/* Breite ziehen */
var rs = null;
document.addEventListener('pointerdown', function (e) {
  var h = e.target.closest('.rsz'); if (!h || !editing || e.button !== 0 || narrow()) return;
  e.preventDefault(); e.stopPropagation();
  var p = h.closest('.panel'), g = findGroup(p.dataset.g), l = lastLay[g.id] || g.layout; if (!l) return;
  closeMenu(); lastSnap = snapshot();
  rs = { p: p, g: g, pid: e.pointerId, l: Object.assign({}, l) }; h.setPointerCapture(e.pointerId);
  document.body.classList.add('dragging', 'resizing'); p.classList.add('ph');
}, true);
addEventListener('pointermove', function (e) {
  if (!rs || e.pointerId !== rs.pid) return;
  var cw = colW(), left = panelsEl.getBoundingClientRect().left + rs.l.x * (cw + GAP);
  var w = Math.max(MINW, Math.min(COLS - rs.l.x, Math.round((e.clientX - left + GAP) / (cw + GAP))));
  if (w !== rs.w) { rs.w = w; layoutPanels({ id: rs.g.id, x: rs.l.x, y: rs.l.y, w: w }); }
});
function endResize(e) { if (!rs || e.pointerId !== rs.pid) return; rs.p.classList.remove('ph'); document.body.classList.remove('dragging', 'resizing'); storeLayout(); rs = null; commit(); }
addEventListener('pointerup', endResize); addEventListener('pointercancel', endResize);

/* Ziehen */
var lastSnap = null, suppressClick = 0;
document.addEventListener('pointerdown', function () { if (editing) lastSnap = snapshot(); }, true);
document.addEventListener('pointerdown', function (e) {
  if (e.button !== 0 || drag || !editing) return;
  var src = e.target.closest('[data-drag]'); if (!src) return;
  if (e.target.closest('.rm,.addb,input,textarea,select,[contenteditable=true]')) return;
  drag = { src: src, kind: src.dataset.drag, x0: e.clientX, y0: e.clientY, x: e.clientX, y: e.clientY, pid: e.pointerId, touch: e.pointerType === 'touch', started: false, armed: e.pointerType !== 'touch' };
  if (drag.touch) drag.timer = setTimeout(function () { if (drag && !drag.started) { drag.armed = true; start(); } }, 230);
});
addEventListener('pointermove', function (e) {
  if (!drag || e.pointerId !== drag.pid) return;
  drag.x = e.clientX; drag.y = e.clientY;
  if (!drag.started) {
    var d = Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0);
    if (drag.armed && d > 5) start(); else if (!drag.armed && d > 9) { clearTimeout(drag.timer); drag = null; }
    return;
  }
  e.preventDefault(); move();
}, { passive: false });
document.addEventListener('touchmove', function (e) { if (drag && (drag.started || drag.armed)) e.preventDefault(); }, { passive: false });
function endDrag(e) { if (!drag || e.pointerId !== drag.pid) return; clearTimeout(drag.timer); if (drag.started) drop(); else drag = null; }
addEventListener('pointerup', endDrag); addEventListener('pointercancel', endDrag);
function start() {
  var d = drag; d.started = true; closeMenu();
  var vis;
  if (d.kind === 'panel') { d.ph = d.src.closest('.panel'); vis = d.ph.querySelector('.pglass'); }
  else if (d.kind === 'new') { d.ph = null; vis = d.src; }
  else { d.ph = d.src; vis = d.src; }
  var r = vis.getBoundingClientRect(); d.r0 = r; d.off = { x: d.x - r.left, y: d.y - r.top };
  var g = vis.cloneNode(true); g.classList.add('ghost'); if (d.kind === 'new') g.classList.add('card');
  g.querySelectorAll('[id]').forEach(function (n) { n.removeAttribute('id'); });
  g.insertAdjacentHTML('beforeend', '<span class="gbadge">' + esc(L.removeOut) + '</span>');
  g.style.left = r.left + 'px'; g.style.top = r.top + 'px'; g.style.width = r.width + 'px'; g.style.height = r.height + 'px';
  document.body.appendChild(g); d.ghost = g;
  if (d.ph) { d.ph.classList.add('ph'); d.origin = { parent: d.ph.parentNode, next: d.ph.nextSibling }; }
  if (d.kind === 'new') { d.spec = d.src.dataset.new; $('sheet').classList.add('peek'); }
  d.svcId = d.kind === 'dock' || d.kind === 'item' ? d.src.dataset.id : null;
  document.body.classList.add('dragging');
  ghostTo(); loop();
}
function ghostTo() { var d = drag; d.ghost.style.transform = 'translate(' + (d.x - d.off.x - d.r0.left) + 'px,' + (d.y - d.off.y - d.r0.top) + 'px) scale(1.04) rotate(' + (d.kind === 'panel' ? .6 : 1.4) + 'deg)'; }
function loop() { if (!drag || !drag.started) return; var y = drag.y, h = innerHeight, v = 0; if (y < 70) v = -(70 - y) / 4; else if (y > h - 70 && drag.kind !== 'dock') v = (y - (h - 70)) / 4; if (v) { scrollBy(0, v); move(true); } drag.raf = requestAnimationFrame(loop); }
function inDock(x, y) { var r = dockEl.getBoundingClientRect(); return x > r.left - 18 && x < r.right + 18 && y > r.top - 24 && y < r.bottom + 18; }
function move(fromLoop) {
  var d = drag; if (!fromLoop) ghostTo();
  var x = d.x, y = d.y, under = document.elementFromPoint(x, y);
  if (d.kind === 'panel' && !narrow()) {
    var pr = panelsEl.getBoundingClientRect(), cw = colW(), grp = findGroup(d.ph.dataset.g), cur = lastLay[grp.id] || grp.layout, w = cur ? cur.w : 4;
    var tx = Math.max(0, Math.min(COLS - w, Math.round((d.x - d.off.x - pr.left) / (cw + GAP)))), ty = Math.max(0, Math.round((d.y - d.off.y - pr.top) / U));
    if (!d.tgt || d.tgt.x !== tx || d.tgt.y !== ty) { d.tgt = { id: grp.id, x: tx, y: ty, w: w }; layoutPanels(d.tgt); }
    return;
  }
  if (d.kind === 'panel') {
    var p = under && under.closest('.panel');
    if (p && p !== d.ph) { var r = p.getBoundingClientRect(), multi = getComputedStyle(panelsEl).gridTemplateColumns.split(' ').length > 1, before = multi ? x < r.left + r.width / 2 : y < r.top + r.height / 2, ref = before ? p : p.nextElementSibling; if (ref !== d.ph && d.ph.nextElementSibling !== ref) flip(function () { panelsEl.insertBefore(d.ph, ref); }); }
    return;
  }
  var dk = inDock(x, y);
  if (d.kind === 'dock') { d.ghost.classList.toggle('out', !dk); if (dk) { d.ph.classList.remove('leaving'); dockOrder(d.ph, x); } else if (!d.ph.classList.contains('leaving')) flip(function () { d.ph.classList.add('leaving'); }); return; }
  if (dk && d.kind === 'item') {
    dockEl.classList.add('hot');
    if (!d.dockPh) {
      var exists = dockEl.querySelector('.ditem[data-id="' + CSS.escape(d.svcId) + '"]');
      if (exists) { d.dockPh = exists; d.dockExisted = true; }
      else if (state.dock.length >= MAX_DOCK) { if (!d.fullShown) { d.fullShown = 1; dockEl.classList.remove('full'); void dockEl.offsetWidth; dockEl.classList.add('full'); toast(L.dockFull(MAX_DOCK)); } return; }
      else { d.dockPh = el(ditemHTML(d.svcId)); d.dockPh.classList.add('ph', 'ph-new'); var slot = dockEl.querySelector('.dslot'); flip(function () { if (slot) slot.replaceWith(d.dockPh); else dockEl.appendChild(d.dockPh); }); }
      if (d.ph.parentNode !== d.origin.parent || d.ph.nextSibling !== d.origin.next) flip(function () { d.origin.parent.insertBefore(d.ph, d.origin.next); });
    }
    dockOrder(d.dockPh, x); return;
  }
  dockEl.classList.remove('hot'); d.fullShown = 0;
  if (d.dockPh) { var dp = d.dockPh; d.dockPh = null; if (!d.dockExisted) flip(function () { dp.replaceWith(el('<span class="dslot"></span>')); }); d.dockExisted = false; }
  var list = under && under.closest('.list'); if (!list) return;
  if (!d.ph) { d.newItem = makeNew(d.spec); if (!d.newItem) return; d.ph = el(itemHTML(d.newItem)); d.ph.classList.add('ph'); }
  var ph = d.ph, it = under.closest('.item'), ref2;
  if (it && it !== ph && list.contains(it)) { var r2 = it.getBoundingClientRect(), bf = it.classList.contains('sz-s') ? x < r2.left + r2.width / 2 : y < r2.top + r2.height / 2; ref2 = bf ? it : it.nextElementSibling; }
  else { var items = Array.prototype.filter.call(list.children, function (c) { return c !== ph; }); if (items.length) { var last = items[items.length - 1].getBoundingClientRect(); if (y < last.bottom && ph.parentNode === list) return; if (y < last.top) return; } ref2 = null; }
  if (ref2 === ph) return; if (ph.parentNode === list && ph.nextElementSibling === ref2) return;
  flip(function () { list.insertBefore(ph, ref2); }); layoutPanels();
}
function dockOrder(ph, x) { var items = Array.prototype.filter.call(dockEl.querySelectorAll('.ditem'), function (i) { return i !== ph; }), ref = dockEl.querySelector('.dslot'); for (var i = 0; i < items.length; i++) { var r = items[i].getBoundingClientRect(); if (x < r.left + r.width / 2) { ref = items[i]; break; } } if (ref === ph || ph.nextElementSibling === ref) return; flip(function () { dockEl.insertBefore(ph, ref); }); }
function drop() {
  var d = drag; drag = null; cancelAnimationFrame(d.raf); suppressClick = Date.now();
  if (d.tgt) { storeLayout(); d.tgt = null; }
  document.body.classList.remove('dragging'); dockEl.classList.remove('hot'); $('sheet').classList.remove('peek');
  var fin = null, after = function () {}, snapAt = lastSnap;
  if (d.kind === 'dock' && d.ph.classList.contains('leaving')) { var p = d.ph; after = function () { p.remove(); commit(); toast(L.removedDock(ITEMS[p.dataset.id].title), snapAt); }; }
  else if (d.kind === 'item' && d.dockPh) { fin = d.dockPh; var dp = d.dockPh; after = function () { dp.classList.remove('ph', 'ph-new'); d.ph.classList.remove('ph'); }; }
  else if (d.kind === 'new' && !d.ph) { if (d.newItem) delete ITEMS[d.newItem.id]; }
  else fin = d.ph;
  var g = d.ghost;
  function finish() { g.remove(); if (fin) fin.classList.remove('ph'); if (d.ph) d.ph.classList.remove('ph'); after(); if (d.kind === 'new' && d.ph) { jitter(d.ph); flashEl(d.ph); } commit(); renderDock(); if (d.kind === 'new') refreshSheet(); }
  if (RM.matches) { finish(); return; }
  var tr = fin ? fin.getBoundingClientRect() : (d.kind === 'new' ? d.src.getBoundingClientRect() : null);
  g.style.transition = 'transform .3s cubic-bezier(.22,1,.36,1),opacity .3s';
  if (tr) { g.style.transformOrigin = '0 0'; g.style.transform = 'translate(' + (tr.left - d.r0.left) + 'px,' + (tr.top - d.r0.top) + 'px) scale(' + tr.width / d.r0.width + ',' + tr.height / d.r0.height + ')'; if (!fin) g.style.opacity = '0'; }
  else { g.style.transform += ' scale(.3)'; g.style.opacity = '0'; }
  setTimeout(finish, 300);
}
function hostName(u) { return shortUrl(u).split(/[\/:]/)[0]; }
function nice(h) { var b = h.split('.')[0]; return b.charAt(0).toUpperCase() + b.slice(1); }
function makeNew(spec) {
  var url = spec.slice(spec.indexOf(':') + 1).trim(); if (!url) return null;
  if (!/^https?:\/\//i.test(url)) url = 'http://' + url;
  var id = rid('entry');
  ITEMS[id] = { id: id, title: nice(hostName(url)), url: url, description: '', icon: { kind: 'symbol', name: 'globe', value: '', color: 'slate' }, check: true, size: 'm' };
  return ITEMS[id];
}
function flashEl(e) { e.classList.remove('flash'); void e.offsetWidth; e.classList.add('flash'); setTimeout(function () { e.classList.remove('flash'); }, 1300); }

/* Klicks */
document.addEventListener('click', function (e) {
  if (!editing) return;
  if (Date.now() - suppressClick < 350 && e.target.closest('[data-drag]')) { e.preventDefault(); return; }
  var rm = e.target.closest('.rm');
  if (rm) {
    e.preventDefault(); var snap = snapshot();
    var di = rm.closest('.ditem'); if (di) { flip(function () { di.remove(); }); commit(); toast(L.removedDock(ITEMS[di.dataset.id].title), snap); return; }
    var it = rm.closest('.item'); if (it) { removeItem(it.dataset.id, snap); return; }
    var p = rm.closest('.panel'); if (p) { var name = p.querySelector('h2').textContent; p.classList.add('gone'); setTimeout(function () { flip(function () { p.remove(); }); commit(); renderDock(); refreshSheet(); }, 260); toast(L.removedGroup(name), snap); }
    return;
  }
  var jig = e.target.closest('.jig');
  if (jig) { e.preventDefault(); var item = jig.closest('.item'); if (item) openMenu(item.dataset.id); return; }
  if (e.target.closest('#addgrp')) addGroup();
});
function removeItem(id, snap) {
  var it = panelsEl.querySelector('.item[data-id="' + CSS.escape(id) + '"]'); closeMenu();
  var nm = ITEMS[id].title;
  if (it) { it.classList.add('gone'); setTimeout(function () { flip(function () { it.remove(); }); delete ITEMS[id]; commit(); renderDock(); refreshSheet(); }, 260); }
  toast(L.removed(nm), snap);
}
function addGroup() {
  var bottom = 0; state.groups.forEach(function (o) { var l = lastLay[o.id] || o.layout, p = panelsEl.querySelector('.panel[data-g="' + CSS.escape(o.id) + '"]'); if (l) bottom = Math.max(bottom, l.y + (p && !narrow() ? Math.ceil((p.querySelector('.pglass').offsetHeight + GAP) / U) : 1)); });
  var g = { id: rid('section'), title: L.newGroup, items: [], layout: { x: 0, y: bottom, w: 4 } };
  state.groups.push(g);
  var n = el(panelHTML(g)); jitter(n);
  panelsEl.appendChild(n); watchPanels(); commit();
  var h = n.querySelector('h2'); n.scrollIntoView({ block: 'center', behavior: RM.matches ? 'auto' : 'smooth' });
  setTimeout(function () { h.focus(); var r = document.createRange(); r.selectNodeContents(h); var s = getSelection(); s.removeAllRanges(); s.addRange(r); }, RM.matches ? 0 : 350);
}
panelsEl.addEventListener('input', function (e) { if (e.target.matches('h2')) commit(); });
panelsEl.addEventListener('paste', function (e) { if (e.target.matches('h2')) { e.preventDefault(); document.execCommand('insertText', false, (e.clipboardData.getData('text/plain') || '').replace(/\s+/g, ' ').slice(0, 80)); } });
panelsEl.addEventListener('keydown', function (e) {
  if (e.target.matches('h2') && e.key === 'Enter') { e.preventDefault(); e.target.blur(); }
  var jig = e.target.closest('.jig'); if (!jig) return; var it = jig.closest('.item'); if (!it) return;
  if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
    e.preventDefault(); var sib = e.key === 'ArrowUp' ? it.previousElementSibling : it.nextElementSibling;
    if (sib) { flip(function () { if (e.key === 'ArrowUp') it.parentNode.insertBefore(it, sib); else it.parentNode.insertBefore(sib, it); }); commit(); it.querySelector('.jig').focus(); }
  }
  if (e.key === 'Delete') removeItem(it.dataset.id, snapshot());
});

/* Glas Menue */
function closeMenu() { if (menu) { menu.remove(); menu = null; } document.querySelectorAll('.item.sel').forEach(function (i) { i.classList.remove('sel'); }); selId = null; }
function refreshItem(id, withFlip) {
  var old = panelsEl.querySelector('.item[data-id="' + CSS.escape(id) + '"]'); if (!old) return;
  var n = el(itemHTML(ITEMS[id])); if (selId === id) n.classList.add('sel'); jitter(n);
  var go = function () { old.replaceWith(n); }; if (withFlip) flip(go); else go();
  markDirty(); updateCounts();
}
function liveLine(it) {
  if (!style.checks) return '<div class="gm-live off">' + esc(L.checksPageOff) + '</div>';
  if (!it.check) return '<div class="gm-live off">' + esc(L.checkOff) + '</div>';
  var s = st(it);
  if (s.k === 'unk') return '<div class="gm-live">' + sig('unk') + esc(L.checkWait) + '</div>';
  return '<div class="gm-live">' + sig(s.k) + esc(s.k === 'up' ? (s.ms != null ? L.upMs(s.ms) : L.reachable) : L.downSince(hm(s.since))) + '</div>';
}
function openMenu(id) {
  closeMenu(); selId = id; var it = ITEMS[id], itemEl = panelsEl.querySelector('.item[data-id="' + CSS.escape(id) + '"]'); itemEl.classList.add('sel');
  var inDockNow = state.dock.indexOf(id) >= 0, ic = it.icon || {};
  var sizes = [['s', L.small], ['m', L.medium], ['l', L.large]];
  var symNames = Object.keys(SYM);
  var icons = (ic.kind !== 'symbol' ? '<button type="button" data-ic="" aria-pressed="true" aria-label="' + esc(L.own) + '">' + glyph(it).replace(/^<span class="glyph[^"]*">/, '').replace(/<\/span>$/, '') + '</button>' : '') +
    symNames.map(function (n) { return '<button type="button" data-ic="' + esc(n) + '" aria-pressed="' + (ic.kind === 'symbol' && ic.name === n) + '" aria-label="' + esc(n) + '">' + svg(SYM[n]) + '</button>'; }).join('') +
    '<button type="button" data-a="upload-icon" class="ic-upload" aria-label="' + esc(L.uploadIcon) + '">' + ui('upload') + '</button>';
  var m = el('<div class="gmenu glhi" role="dialog" aria-label="' + esc(L.editItem(it.title)) + '">' +
    '<div class="gm-h"><span class="gh"></span><b></b><button type="button" class="xbtn" data-a="close" aria-label="' + esc(L.close) + '">' + ui('x') + '</button></div>' +
    '<div class="gm-sz" role="group" aria-label="' + esc(L.size) + '">' + sizes.map(function (z) { return '<button type="button" class="z-' + z[0] + '" data-sz="' + z[0] + '" aria-pressed="' + (it.size === z[0]) + '"><i></i>' + esc(z[1]) + '</button>'; }).join('') + '</div>' +
    '<div class="gm-card"><div class="gm-row"><span><b>' + esc(L.check) + '</b><small>' + esc(L.checkInfo) + '</small></span><button type="button" class="tog" role="switch" data-t="check" aria-checked="' + !!it.check + '" aria-label="' + esc(L.check) + '"></button></div><div class="live">' + liveLine(it) + '</div></div>' +
    '<div class="gm-card"><label class="gm-f"><span>' + esc(L.name) + '</span><input data-f="title" maxlength="80"></label><label class="gm-f"><span>' + esc(L.address) + '</span><input data-f="url" class="mono" spellcheck="false" maxlength="2048"></label><label class="gm-f"><span>' + esc(L.line) + '</span><input data-f="description" maxlength="160"></label></div>' +
    '<div class="gm-card"><div class="gm-lab">' + esc(L.symbol) + '</div><div class="gm-icons">' + icons + '</div><div class="gm-lab">' + esc(L.color) + '</div><div class="gm-colors" role="group" aria-label="' + esc(L.color) + '">' + COLORS.map(function (c) { return '<button type="button" class="t-' + c + '" data-c="' + c + '" aria-pressed="' + (tint(it) === c) + '" aria-label="' + c + '"></button>'; }).join('') + '</div></div>' +
    '<div class="gm-card"><div class="gm-row"><span><b>' + esc(L.inDock) + '</b><small>' + esc(L.taken(state.dock.length, MAX_DOCK)) + '</small></span><button type="button" class="tog" role="switch" data-t="dock" aria-checked="' + inDockNow + '"' + (!inDockNow && state.dock.length >= MAX_DOCK ? ' disabled' : '') + ' aria-label="' + esc(L.inDock) + '"></button></div></div>' +
    '<button type="button" class="gm-del" data-a="del">' + ui('trash') + esc(L.delItem) + '</button></div>');
  m.querySelector('.gh').outerHTML = glyph(it);
  m.querySelector('.gm-h b').textContent = it.title;
  m.querySelector('[data-f=title]').value = it.title;
  m.querySelector('[data-f=url]').value = it.url;
  m.querySelector('[data-f=description]').value = it.description || '';
  document.body.appendChild(m); menu = m;
  var r = itemEl.getBoundingClientRect(), mob = innerWidth <= 640;
  if (mob) m.classList.add('m');
  else { var mh = m.offsetHeight, top = r.bottom + scrollY + 10; if (r.bottom + mh + 12 > innerHeight && r.top > mh + 12) top = r.top + scrollY - mh - 10; m.style.top = top + 'px'; m.style.left = Math.max(12, Math.min(r.left + scrollX, innerWidth - m.offsetWidth - 12)) + 'px'; }
  function head() { var g = m.querySelector('.gm-h .glyph'); g.outerHTML = glyph(it); }
  m.addEventListener('click', function (e) {
    var b = e.target.closest('button'); if (!b) return;
    if (b.dataset.a === 'close') closeMenu();
    else if (b.dataset.a === 'del') removeItem(id, snapshot());
    else if (b.dataset.a === 'upload-icon') { $('iconfile').dataset.target = id; $('iconfile').click(); }
    else if (b.dataset.sz) { it.size = b.dataset.sz; m.querySelectorAll('[data-sz]').forEach(function (x) { x.setAttribute('aria-pressed', x === b); }); refreshItem(id, true); }
    else if (b.dataset.ic !== undefined) { if (b.dataset.ic) it.icon = { kind: 'symbol', name: b.dataset.ic, value: '', color: tint(it) }; m.querySelectorAll('[data-ic]').forEach(function (x) { x.setAttribute('aria-pressed', x === b); }); head(); refreshItem(id); renderDock(); }
    else if (b.dataset.c) { it.icon = Object.assign({}, it.icon, { color: b.dataset.c }); m.querySelectorAll('[data-c]').forEach(function (x) { x.setAttribute('aria-pressed', x === b); }); head(); refreshItem(id); renderDock(); }
    else if (b.dataset.t === 'check') { it.check = !it.check; b.setAttribute('aria-checked', it.check); m.querySelector('.live').innerHTML = liveLine(it); refreshItem(id); renderDock(); }
    else if (b.dataset.t === 'dock') { var on = b.getAttribute('aria-checked') !== 'true'; if (on && state.dock.length < MAX_DOCK) state.dock.push(id); if (!on) state.dock = state.dock.filter(function (x) { return x !== id; }); b.setAttribute('aria-checked', state.dock.indexOf(id) >= 0); markDirty(); renderDock(); m.querySelector('[data-t=dock]').closest('.gm-row').querySelector('small').textContent = L.taken(state.dock.length, MAX_DOCK); }
  });
  m.addEventListener('input', function (e) {
    var f = e.target.dataset.f; if (!f) return; var v = e.target.value;
    if (f === 'url') { var ok = /^(https?:\/\/)?[^\s\/:]+(:\d+)?(\/\S*)?$/i.test(v.trim()); e.target.setAttribute('aria-invalid', !ok); if (!ok) return; v = /^https?:\/\//i.test(v.trim()) ? v.trim() : 'http://' + v.trim(); }
    if (f === 'title') { if (!v.trim()) return; m.querySelector('.gm-h b').textContent = v; }
    it[f] = v; refreshItem(id); renderDock();
  });
  if (!mob) m.querySelector('[data-sz][aria-pressed=true]').focus({ preventScroll: true });
}
document.addEventListener('pointerdown', function (e) { if (menu && !e.target.closest('.gmenu,.item.sel')) closeMenu(); });
document.addEventListener('keydown', function (e) { if (e.key === 'Escape') { if (menu) { var id = selId; closeMenu(); var j = panelsEl.querySelector('.item[data-id="' + CSS.escape(id) + '"] .jig'); if (j) j.focus(); } else closeSheet(); } });

/* Toast */
var tt;
function toast(t, snap, err) {
  var Tt = $('toast'); $('toast-t').textContent = t; var u = $('toast-u'); u.hidden = !snap;
  u.onclick = function () { restore(snap); Tt.classList.remove('on'); };
  Tt.classList.toggle('err', !!err); Tt.classList.add('on'); clearTimeout(tt); tt = setTimeout(function () { Tt.classList.remove('on'); }, err ? 8000 : 5000);
}

/* Galerie */
var sheet = $('sheet'), sbody = $('sbody');
function openSheet(tab) { openTab = tab; closeMenu(); sheet.classList.add('open'); document.querySelectorAll('#tabs button').forEach(function (b) { b.setAttribute('aria-selected', b.dataset.tab === tab); }); refreshSheet(); }
function closeSheet() { sheet.classList.remove('open', 'peek'); }
$('tabs').onclick = function (e) { var b = e.target.closest('button'); if (b) openSheet(b.dataset.tab); };
$('s-close').onclick = closeSheet;
function targetSel() { return '<label class="target">' + esc(L.addTo) + '<select id="tgt">' + state.groups.map(function (g) { return '<option value="' + esc(g.id) + '">' + esc(g.title || L.noName) + '</option>'; }).join('') + '</select><span>' + esc(L.orDrag) + '</span></label>'; }
function usedHosts() { var s = {}; Object.keys(ITEMS).forEach(function (k) { s[hostName(ITEMS[k].url)] = 1; }); return s; }
function refreshSheet() {
  if (!sheet.classList.contains('open')) return;
  if (openTab === 'dienste') {
    var used = usedHosts(), sug = suggestions.filter(function (s) { return !used[hostName(s.url)]; });
    sbody.innerHTML = (state.groups.length ? targetSel() : '<p class="empty-s">' + esc(L.needGroup) + '</p>') +
      '<h3>' + esc(L.found) + ' <small>' + esc(L.foundInfo) + '</small></h3><div class="cards">' +
      (sug.length ? sug.map(function (s) { return '<div class="card" data-drag="new" data-new="url:' + esc(s.url) + '"><span class="glyph t-slate">' + svg(SYM.globe || P.globe) + '</span><span class="tx"><b>' + esc(nice(s.name)) + '</b><small class="mono">' + esc(s.name) + ', ' + esc(L.foundTag) + '</small></span><button type="button" class="addb" data-add="url:' + esc(s.url) + '" aria-label="' + esc(L.added(s.name)) + '">' + ui('plus') + '</button></div>'; }).join('') : '<p class="empty-s">' + esc(L.foundNone) + '</p>') +
      '</div><div class="sec2"><h3>' + esc(L.ownAddr) + '</h3><form class="own" id="own"><input id="ownh" placeholder="' + esc(L.ownPh) + '" spellcheck="false" aria-label="' + esc(L.address) + '"><button type="submit">' + esc(L.add) + '</button></form></div>';
    $('own').onsubmit = function (e) { e.preventDefault(); var v = $('ownh').value.trim(); if (!/^(https?:\/\/)?[^\s\/:]+(:\d+)?(\/\S*)?$/i.test(v)) { toast(L.badUrl, null, true); return; } addTo('url:' + v); };
  }
  if (openTab === 'stil') {
    var cur = style.background;
    sbody.innerHTML = '<h3>' + esc(L.bg) + ' <small>' + esc(L.bgInfo) + '</small></h3><div class="bgs" role="radiogroup" aria-label="' + esc(L.bg) + '">' +
      BGS.map(function (k) { return '<button type="button" class="bgt" role="radio" aria-checked="' + (cur === k) + '" data-bg="' + k + '"><span class="th pal-' + k + '">' + bgSVG(k) + '</span>' + esc(L.bgs[k]) + '</button>'; }).join('') +
      '<button type="button" class="bgt" role="radio" aria-checked="' + (cur === 'foto') + '" data-bg="foto"><span class="th"><span class="fo">' + (style.photo ? '' : ui('photo')) + '</span></span>' + esc(L.photo) + '</button></div>' +
      (style.photo ? '<div class="bg-photo-acts"><button type="button" data-photo="swap">' + ui('upload') + esc(L.photoSwap) + '</button><button type="button" data-photo="clear">' + ui('trash') + esc(L.photoClear) + '</button></div>' : '') +
      '<div class="sec2"><h3>' + esc(L.glass) + '</h3><div class="sliders"><div class="sl"><label for="r-blur">' + esc(L.blur) + ' <span id="v-blur">' + style.blur + ' px</span></label><input type="range" id="r-blur" min="0" max="48" value="' + style.blur + '"></div><div class="sl"><label for="r-ga">' + esc(L.opacity) + ' <span id="v-ga">' + style.opacity + ' %</span></label><input type="range" id="r-ga" min="20" max="90" value="' + style.opacity + '"></div></div></div>' +
      '<div class="sec2"><h3>' + esc(L.theme) + '</h3><div class="seg" role="radiogroup">' + [['auto', L.tAuto], ['zeit', L.tTime], ['light', L.tLight], ['dark', L.tDark]].map(function (a) { return '<button type="button" role="radio" data-mode="' + a[0] + '" aria-checked="' + (style.theme === a[0]) + '">' + esc(a[1]) + '</button>'; }).join('') + '</div><p class="cap">' + esc(L.timeInfo) + '</p></div>' +
      '<div class="sec2"><h3>' + esc(L.checksAll) + '</h3><div class="gm-card"><div class="gm-row"><span><b>' + esc(L.checksPage) + '</b><small>' + esc(L.checksPageInfo) + '</small></span><button type="button" class="tog" role="switch" data-t="checks" aria-checked="' + !!style.checks + '" aria-label="' + esc(L.checksPage) + '"></button></div></div></div>';
    if (style.photo) sbody.querySelector('.fo').style.backgroundImage = 'url("' + style.photo + '")';
    $('r-blur').oninput = function (e) { style.blur = +e.target.value; applyGlass(); $('v-blur').textContent = style.blur + ' px'; markDirty(); };
    $('r-ga').oninput = function (e) { style.opacity = +e.target.value; applyGlass(); $('v-ga').textContent = style.opacity + ' %'; markDirty(); };
  }
}
sbody.addEventListener('click', function (e) {
  var a = e.target.closest('[data-add]'); if (a) { addTo(a.dataset.add); return; }
  var p = e.target.closest('[data-photo]'); if (p) {
    if (p.dataset.photo === 'swap') { $('file').click(); return; }
    style.photo = ''; if (style.background === 'foto') style.background = 'berge';
    applyBg(); markDirty(); refreshSheet(); toast(L.photoGone, null); return;
  }
  var b = e.target.closest('[data-bg]'); if (b) { if (b.dataset.bg === 'foto' && !style.photo) { $('file').click(); return; } style.background = b.dataset.bg; applyBg(); markDirty(); refreshSheet(); return; }
  var c = e.target.closest('[data-t=checks]'); if (c) { style.checks = !style.checks; c.setAttribute('aria-checked', style.checks); markDirty(); refreshStatus(); renderDock(); return; }
  var m = e.target.closest('[data-mode]'); if (m) { style.theme = m.dataset.mode; applyTheme(); markDirty(); refreshSheet(); }
});
$('file').onchange = function (e) {
  var f = e.target.files[0]; e.target.value = ''; if (!f) return;
  var img = new Image(), url = URL.createObjectURL(f);
  img.onload = function () {
    var max = 1920, w = img.naturalWidth, h = img.naturalHeight, k = Math.min(1, max / Math.max(w, h));
    var c = document.createElement('canvas'); c.width = Math.round(w * k); c.height = Math.round(h * k);
    c.getContext('2d').drawImage(img, 0, 0, c.width, c.height); URL.revokeObjectURL(url);
    var q = .82, data = c.toDataURL('image/jpeg', q);
    while (data.length > 760000 && q > .4) { q -= .1; data = c.toDataURL('image/jpeg', q); }
    style.photo = data; style.background = 'foto'; applyBg(); markDirty(); refreshSheet();
  };
  img.onerror = function () { URL.revokeObjectURL(url); toast(L.photoBad, null, true); };
  img.src = url;
};
$('iconfile').onchange = function (e) {
  var f = e.target.files[0]; e.target.value = ''; if (!f) return;
  var tid = e.target.dataset.target, it = ITEMS[tid]; if (!it) return;
  var img = new Image(), url = URL.createObjectURL(f);
  img.onload = function () {
    var size = 96, c = document.createElement('canvas'); c.width = size; c.height = size;
    var ctx = c.getContext('2d'), w = img.naturalWidth || size, h = img.naturalHeight || size;
    var sc = Math.min(size / w, size / h), dw = w * sc, dh = h * sc;
    ctx.drawImage(img, (size - dw) / 2, (size - dh) / 2, dw, dh);
    URL.revokeObjectURL(url);
    var data = c.toDataURL('image/png');
    if (data.length > 48 * 1024) { toast(L.iconTooBig, null, true); return; }
    it.icon = { kind: 'image', name: '', value: data, color: tint(it) };
    markDirty(); refreshItem(tid); renderDock();
    if (menu) { menu.querySelector('.gh').outerHTML = glyph(it); menu.querySelector('.gm-h b').textContent = it.title; }
  };
  img.onerror = function () { URL.revokeObjectURL(url); toast(L.iconBad, null, true); };
  img.src = url;
};
function addTo(spec) {
  if (!state.groups.length) { toast(L.needGroup, null, true); return; }
  var gid = ($('tgt') || {}).value || state.groups[0].id, it = makeNew(spec); if (!it) return;
  var list = panelsEl.querySelector('.panel[data-g="' + CSS.escape(gid) + '"] .list'); if (!list) return;
  var n = el(itemHTML(it)); jitter(n); flip(function () { list.appendChild(n); }); commit(); refreshSheet();
  n.scrollIntoView({ block: 'center', behavior: RM.matches ? 'auto' : 'smooth' }); flashEl(n); toast(L.added(it.title), null);
}

/* Speichern */
function payload() {
  var p = JSON.parse(JSON.stringify(portal));
  p.sections = byPos(state.groups).map(function (g) { return { id: g.id, title: g.title, layout: g.layout, entries: g.items.filter(function (id) { return ITEMS[id]; }).map(function (id) { var it = ITEMS[id]; return { id: it.id, title: it.title, url: it.url, description: it.description || '', icon: it.icon, check: !!it.check, size: it.size }; }) }; });
  p.dock = state.dock.slice(); p.style = style;
  delete p.localTls;
  return p;
}
function save() {
  var btn = $('b-done'); btn.disabled = true; btn.textContent = L.saving;
  fetch(D.saveUrl, { method: 'PUT', credentials: 'same-origin', headers: { 'content-type': 'application/json' }, body: JSON.stringify(payload()) })
    .then(function (r) { return r.json().then(function (j) { return { ok: r.ok, j: j }; }, function () { return { ok: r.ok, j: {} }; }); })
    .then(function (res) {
      if (!res.ok) throw new Error(res.j && res.j.error || res.j && res.j.message || '');
      dirty = false; location.href = D.backUrl;
    })
    .catch(function (err) { btn.disabled = false; btn.textContent = L.done; toast(L.saveFail + (err.message ? ': ' + err.message : ''), null, true); });
}
function setEditing(on) { if (!on) closeMenu(); else if (qEl.value) qEl.value = ''; closeSheet(); editing = on; renderAll(); if (!on) window.scrollTo({ top: 0, behavior: RM.matches ? 'auto' : 'smooth' }); }
$('b-done').onclick = save;
$('b-cancel').onclick = function () { if (!dirty || confirm(L.leave)) { dirty = false; location.href = D.backUrl; } };
$('b-prev').onclick = function () { setEditing(false); };
$('b-edit').onclick = function () { setEditing(true); };
$('b-add').onclick = function () { openSheet('dienste'); };
$('b-style').onclick = function () { openSheet('stil'); };
$('b-grp').onclick = addGroup;
addEventListener('beforeunload', function (e) { if (dirty) { e.preventDefault(); e.returnValue = ''; } });
document.addEventListener('click', function (e) { if (!editing && e.target.closest('.jig')) e.preventDefault(); }, true);
})();
