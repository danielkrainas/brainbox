import { icon } from './icons.js';
import { S, isAdmin, assignedTo, assignmentsOf, modules as allModules, catalogModule, ACTIVE_PHASES, game, status, catalogGame, updatesAvailable, featured, entry, kept, libraryIds, sources, source, sourceName, multi } from './store.js';
import * as V from './views.js';
import * as P from './people.js';
import * as M from './modules.js';
import * as PL from './player.js';
import * as D from './dashboard.js';
import { applyTheme, accentVars, esc } from './util.js';

const T = window.__TAURI__;
const invoke = T.core.invoke;
const listen = T.event.listen;
const appWindow = T.window.getCurrentWindow();

const $ = (sel) => document.querySelector(sel);
const main = $('#main');
const sidebarEl = $('#sidebar');
const gateEl = $('#gate');
const screenEl = $('#screen');

// ---------------------------------------------------------------- helpers

/** Write to the launcher's log file (Settings → Help → Open log folder). */
export function logUi(level, message) {
  invoke('log_ui', { level, message: String(message) }).catch(() => {});
}

async function call(cmd, args) {
  try {
    return await invoke(cmd, args);
  } catch (e) {
    if (String(e).startsWith(ADMIN_LOCKED)) {
      await loadSession();
      toast({ title: 'Admin mode locked', sub: 'Sign in again to continue.', kind: 'err' });
      throw e;
    }
    logUi('warn', `${cmd} failed: ${e}`);
    toast({ title: 'Something went wrong', sub: String(e), kind: 'err' });
    throw e;
  }
}

/** Must match session::ADMIN_LOCKED in the backend. */
const ADMIN_LOCKED = 'Admin mode is locked.';

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Older WebViews: fall back to a hidden textarea.
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.cssText = 'position:fixed;opacity:0;top:0;left:0';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand('copy');
    ta.remove();
    return ok;
  }
}

export function toast({ title, sub = '', kind = '', g = null, ms = 5000 }) {
  const el = document.createElement('div');
  el.className = `toast ${kind}`;
  const ic = g ? V.iconArt(g) : icon(kind === 'err' ? 'alert' : kind === 'ok' ? 'check' : 'info');
  el.innerHTML = `<div class="ti">${ic}</div><div><div class="tt">${esc(title)}</div>${sub ? `<div class="ts">${esc(sub)}</div>` : ''}</div>`;
  el.addEventListener('click', () => dismiss());
  $('#toasts').appendChild(el);
  const dismiss = () => {
    el.classList.add('out');
    setTimeout(() => el.remove(), 260);
  };
  setTimeout(dismiss, ms);
}

function confirmModal({ title, text, ok = 'Confirm', danger = false }) {
  return new Promise((resolve) => {
    const ov = $('#overlay');
    ov.innerHTML = `<div class="modal" role="dialog"><h3>${esc(title)}</h3><p>${esc(text)}</p>
      <div class="acts"><button class="btn ghost" data-m="0">Cancel</button><button class="btn ${danger ? 'danger' : 'primary'}" data-m="1">${esc(ok)}</button></div></div>`;
    ov.hidden = false;
    const done = (v) => {
      ov.hidden = true;
      ov.innerHTML = '';
      ov.onclick = null;
      closeOverlay = null;
      resolve(v);
    };
    closeOverlay = () => done(false);
    ov.onclick = (e) => {
      const b = e.target.closest('[data-m]');
      if (b) done(b.dataset.m === '1');
      else if (e.target === ov) done(false);
    };
    ov.querySelector('[data-m="1"]').focus();
  });
}
let closeOverlay = null;

/**
 * A small form in a modal. `submit(values)` runs on OK; if it throws, the
 * message is shown inline and the modal stays open. Resolves to `submit`'s
 * result, or undefined when cancelled. `extra`: HTML under the fields
 * (buttons in it with data-m="<name>" call `onExtra(name, close)`).
 */
function formModal({ title, text = '', fields, ok = 'Save', danger = false, submit, extra = '', onExtra }) {
  return new Promise((resolve) => {
    const ov = $('#overlay');
    const field = (f) => `<label class="field"><span>${esc(f.label)}</span><input class="input" name="${esc(f.name)}" type="${f.type || 'text'}" value="${esc(f.value ?? '')}"
      ${f.placeholder ? `placeholder="${esc(f.placeholder)}"` : ''} ${f.attrs || ''} autocomplete="off" spellcheck="false"></label>`;
    ov.innerHTML = `<div class="modal" role="dialog"><h3>${esc(title)}</h3>${text ? `<p>${text}</p>` : ''}
      <form class="form" novalidate>${fields.map(field).join('')}<p class="form-err selectable" role="alert" hidden></p>${extra}
      <div class="acts"><button type="button" class="btn ghost" data-m="cancel">Cancel</button><button class="btn ${danger ? 'danger' : 'primary'}" data-m="ok">${esc(ok)}</button></div></form></div>`;
    ov.hidden = false;
    const form = ov.querySelector('form');
    const errEl = form.querySelector('.form-err');
    const okBtn = form.querySelector('[data-m="ok"]');
    const done = (v) => {
      ov.hidden = true;
      ov.innerHTML = '';
      ov.onclick = null;
      closeOverlay = null;
      resolve(v);
    };
    closeOverlay = () => done(undefined);
    ov.onclick = (e) => {
      const m = e.target.closest('[data-m]')?.dataset.m;
      if (m === 'cancel' || e.target === ov) done(undefined);
      else if (m && m !== 'ok') onExtra?.(m, done);
    };
    form.onsubmit = async (e) => {
      e.preventDefault();
      const values = Object.fromEntries(new FormData(form));
      okBtn.disabled = true;
      try {
        done(await submit(values));
      } catch (err) {
        errEl.textContent = String(err);
        errEl.hidden = false;
        okBtn.disabled = false;
        form.querySelector('input')?.select();
      }
    };
    form.querySelector('input')?.focus();
  });
}

/**
 * Pick any number of items. `groups`: [{ label?, items: [{ id, label, sub?, lead?, checked }] }]
 * (`lead` is HTML shown before the label). Resolves to the Set of checked
 * ids, or undefined when cancelled.
 */
function checklistModal({ title, text = '', groups, ok = 'Save', empty = 'Nothing to choose from.' }) {
  return new Promise((resolve) => {
    const ov = $('#overlay');
    const items = groups.flatMap((g) => g.items);
    const row = (it) => `<label class="check-row"><input type="checkbox" value="${esc(it.id)}"${it.checked ? ' checked' : ''}>
      ${it.lead || ''}<span class="grow"><span class="t">${esc(it.label)}</span>${it.sub ? `<span class="s">${esc(it.sub)}</span>` : ''}</span></label>`;
    const body = items.length
      ? `<div class="check-list">${groups.filter((g) => g.items.length).map((g) => `${g.label ? `<div class="check-group">${esc(g.label)}</div>` : ''}${g.items.map(row).join('')}`).join('')}</div>`
      : `<p class="check-empty">${esc(empty)}</p>`;
    ov.innerHTML = `<div class="modal wide" role="dialog"><h3>${esc(title)}</h3>${text ? `<p>${text}</p>` : ''}${body}
      <div class="acts"><button class="btn ghost" data-m="cancel">Cancel</button>${items.length ? `<button class="btn primary" data-m="ok">${esc(ok)}</button>` : ''}</div></div>`;
    ov.hidden = false;
    const done = (v) => {
      ov.hidden = true;
      ov.innerHTML = '';
      ov.onclick = null;
      closeOverlay = null;
      resolve(v);
    };
    closeOverlay = () => done(undefined);
    ov.onclick = (e) => {
      const m = e.target.closest('[data-m]')?.dataset.m;
      if (m === 'cancel' || e.target === ov) done(undefined);
      else if (m === 'ok') done(new Set([...ov.querySelectorAll('input[type=checkbox]:checked')].map((i) => i.value)));
    };
    (ov.querySelector('input') || ov.querySelector('[data-m]'))?.focus();
  });
}

/** Apply a checklist result: assign what was ticked, unassign what was
 *  unticked. `args(ids)` builds the command arguments for a batch. */
async function applyAssignments(args, before, after) {
  const add = [...after].filter((x) => !before.has(x));
  const remove = [...before].filter((x) => !after.has(x));
  if (add.length) await call('assign_modules', args(add));
  if (remove.length) await call('unassign_modules', args(remove));
  return { added: add.length, removed: remove.length };
}

// ---------------------------------------------------------------- adding catalogs

const plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`;
const hostOf = (u) => { try { return new URL(u).host || u; } catch { return u; } };

/**
 * The "add a catalog" dialog: ask for a URL/path (unless given), fetch and
 * describe it, and add it once confirmed. Also handles exported catalog
 * lists. `fromLink`: opened by a brainbox://add link, so it warns about trust
 * and only accepts web addresses.
 */
function addCatalogFlow({ url = '', name = null, fromLink = false, importing = false } = {}) {
  return new Promise((resolve) => {
    if (!S.config?.allowAddingCatalogs) {
      toast({ title: "Can't add catalogs", sub: `${S.config?.name || 'Brainbox'} only uses its built-in catalog.`, kind: 'err' });
      return resolve();
    }
    const ov = $('#overlay');
    let closed = false;
    let preview = null;
    const close = () => {
      closed = true;
      ov.hidden = true;
      ov.innerHTML = '';
      ov.onclick = null;
      closeOverlay = null;
      resolve();
    };
    const show = (html, cls = '') => {
      if (closed) return;
      ov.innerHTML = `<div class="modal add-cat ${cls}" role="dialog">${html}</div>`;
      ov.hidden = false;
    };
    closeOverlay = close;

    const askUrl = (err = '') => {
      show(`<h3>${importing ? 'Import a catalog list' : 'Add a catalog'}</h3>
        <p>${importing ? 'Enter the path or URL of a <code>brainbox-catalogs.json</code> file exported from another Brainbox.' : 'Paste the catalog address a publisher gave you (a local file path works too).'}</p>
        <input class="input" id="cat-url" type="text" value="${esc(url)}" placeholder="${importing ? '/home/you/Downloads/brainbox-catalogs.json' : 'https://example.com/catalog.json'}" spellcheck="false" autocomplete="off">
        ${err ? `<p class="modal-err selectable">${esc(err)}</p>` : ''}
        <div class="acts"><button class="btn ghost" data-m="cancel">Cancel</button><button class="btn primary" data-m="next">Continue</button></div>`);
      const inp = $('#cat-url');
      inp.focus();
      inp.select();
      inp.onkeydown = (e) => { if (e.key === 'Enter') { e.preventDefault(); next(); } };
    };
    const next = () => {
      const v = $('#cat-url')?.value.trim();
      if (v) { url = v; check(); }
    };
    const failed = (msg) => {
      if (!fromLink) return askUrl(msg);
      show(`<h3>Couldn't add this catalog</h3><p class="selectable">${esc(msg)}</p><code class="cat-url selectable">${esc(url)}</code>
        <div class="acts"><button class="btn primary" data-m="cancel">Close</button></div>`);
    };
    const check = async () => {
      show(`<h3>Checking catalog…</h3><code class="cat-url selectable">${esc(url)}</code><div class="modal-spin"><span class="spinner"></span></div>
        <div class="acts"><button class="btn ghost" data-m="cancel">Cancel</button></div>`);
      try {
        preview = await invoke('preview_source', { url, fromLink });
      } catch (e) {
        return failed(String(e));
      }
      confirmView();
    };
    const confirmView = () => {
      const p = preview;
      if (p.kind === 'list') {
        const fresh = p.entries.filter((e) => !e.existing);
        show(`<h3>Import ${plural(p.entries.length, 'catalog')}?</h3>
          <div class="cat-list">${p.entries.map((e) => `<div class="cat-li${e.existing ? ' have' : ''}">
            ${V.sourceIcon({ id: e.url, name: e.name || hostOf(e.url) })}<div class="grow"><div class="t">${esc(e.name || hostOf(e.url))}</div><code>${esc(e.url)}</code></div>
            ${e.existing ? '<span class="pill muted">Already added</span>' : e.enabled ? '' : '<span class="pill muted">Off</span>'}</div>`).join('')}</div>
          <p>Only import lists from people you trust: their modules will be shown to your students.</p>
          <div class="acts"><button class="btn ghost" data-m="cancel">${fresh.length ? 'Cancel' : 'Close'}</button>${fresh.length ? `<button class="btn primary" data-m="import">Add ${plural(fresh.length, 'catalog')}</button>` : ''}</div>`);
        return;
      }
      const title = p.name || name || p.publisher || hostOf(p.url);
      const already = p.existing && p.existingEnabled;
      const more = p.moduleCount > p.modules.length ? ', …' : '';
      show(`<div class="cat-head">${V.sourceIcon({ id: p.url, name: title, icon: p.icon, accent: p.accent }, 'src-ic xl')}
          <div><div class="kicker">${fromLink && !already ? 'Add this catalog?' : 'Catalog'}</div><h3>${esc(title)}</h3>${p.publisher && p.publisher !== title ? `<div class="pub">by ${esc(p.publisher)}</div>` : ''}</div></div>
        ${p.description ? `<p>${esc(p.description)}</p>` : ''}
        <div class="cat-games"><b>${plural(p.moduleCount, 'module')}</b>${p.modules.length ? ` — ${p.modules.map(esc).join(', ')}${more}` : ''}</div>
        <code class="cat-url selectable">${esc(p.url)}</code>
        ${already ? `<p class="cat-note">${icon('check')} You already have this catalog.</p>`
          : fromLink ? `<p class="cat-note warn">${icon('info')} A link asked to add this catalog to ${esc(S.config.name)}. Only add catalogs from people you trust: their modules will be shown to your students, and interactive ones run on this computer.</p>` : ''}
        <div class="acts"><button class="btn ghost" data-m="cancel">${already ? 'Close' : 'Cancel'}</button>${already ? '' : `<button class="btn primary" data-m="add">${p.existing ? 'Turn it on' : 'Add catalog'}</button>`}</div>`);
      const m = ov.querySelector('.modal');
      if (m && p.accent) m.setAttribute('style', accentVars(p.accent));
    };
    const add = async () => {
      const p = preview;
      const title = p.name || name || p.publisher || hostOf(p.url);
      show(`<h3>Adding ${esc(title)}…</h3><div class="modal-spin"><span class="spinner"></span></div>`);
      try {
        await invoke('add_source', { url: p.url, name });
      } catch (e) {
        return failed(String(e));
      }
      close();
      toast({ title: `Added ${title}`, sub: `${plural(p.moduleCount, 'module')} — find them under Modules.`, kind: 'ok' });
    };
    const importAll = async () => {
      show(`<h3>Adding catalogs…</h3><div class="modal-spin"><span class="spinner"></span></div>`);
      try {
        const n = await invoke('import_sources', { entries: preview.entries.map(({ url, name, enabled }) => ({ url, name, enabled })) });
        close();
        toast({ title: `Added ${plural(n, 'catalog')}`, kind: 'ok' });
      } catch (e) {
        failed(String(e));
      }
    };

    ov.onclick = (e) => {
      const b = e.target.closest('[data-m]');
      const m = b?.dataset.m;
      if (m === 'cancel' || (!b && e.target === ov)) close();
      else if (m === 'next') next();
      else if (m === 'add') add();
      else if (m === 'import') importAll();
    };
    if (url) check();
    else askUrl();
  });
}

// brainbox://add links are shown one at a time.
let linkQueue = Promise.resolve();
async function takePendingLinks() {
  if (!isAdmin()) return;
  const reqs = await invoke('take_pending_links');
  for (const r of reqs) linkQueue = linkQueue.then(() => addCatalogFlow({ url: r.url, name: r.name, fromLink: true }));
}

function lightbox(shots, index) {
  const ov = $('#overlay');
  let i = index;
  const draw = () => {
    ov.innerHTML = `<img class="lightbox" src="${esc(shots[i])}" alt="">
      <button class="btn icon subtle lb-close" data-lb="close">${icon('x')}</button>
      ${shots.length > 1 ? `<button class="btn icon subtle lb-nav prev" data-lb="-1">${icon('back')}</button><button class="btn icon subtle lb-nav next" data-lb="1">${icon('forward')}</button>` : ''}`;
  };
  const close = () => {
    ov.hidden = true;
    ov.innerHTML = '';
    ov.onclick = null;
    closeOverlay = null;
    document.removeEventListener('keydown', onKey);
  };
  const step = (d) => { i = (i + d + shots.length) % shots.length; draw(); };
  const onKey = (e) => {
    if (e.key === 'ArrowLeft') step(-1);
    if (e.key === 'ArrowRight') step(1);
  };
  draw();
  ov.hidden = false;
  closeOverlay = close;
  document.addEventListener('keydown', onKey);
  ov.onclick = (e) => {
    const b = e.target.closest('[data-lb]');
    if (b?.dataset.lb === 'close' || e.target === ov) close();
    else if (b) step(Number(b.dataset.lb));
  };
}

// ---------------------------------------------------------------- routing & rendering

/** Admin pages. (Toybox's library, game and downloads pages are no longer
 *  reachable; their code goes with the game backend.) */
const ADMIN_ROUTES = ['dashboard', 'family', 'student', 'modules', 'module', 'news', 'settings'];

function parseRoute() {
  const parts = location.hash.replace(/^#\/?/, '').split('/');
  const name = parts[0] || 'dashboard';
  const id = parts[1] ? decodeURIComponent(parts[1]) : null;
  return ADMIN_ROUTES.includes(name) ? { name, id } : { name: 'dashboard', id: null };
}

function pageHtml() {
  const r = S.route;
  switch (r.name) {
    case 'dashboard': return D.dashboardPage();
    case 'family': return P.familyPage();
    case 'student': return P.studentPage(r.id);
    case 'module': return M.modulePage(r.id);
    case 'modules': return M.modulesPage();
    case 'news': return V.newsPage();
    case 'settings': return V.settingsPage();
    default: return D.dashboardPage();
  }
}

let renderQueued = false;
function render({ enter = false } = {}) {
  renderQueued = false;
  const gate = V.updateGate();
  gateEl.innerHTML = gate;
  gateEl.hidden = !gate;
  const mode = P.screenMode();
  document.body.dataset.mode = mode ? 'screen' : 'admin';
  screenEl.hidden = !mode;
  if (mode) {
    renderScreen(mode);
    return;
  }
  screenEl.innerHTML = '';
  lastScreen = lastMode = null;
  const scroll = main.scrollTop;
  main.innerHTML = pageHtml();
  if (enter) {
    main.firstElementChild?.classList.add('enter');
    main.querySelector('.page')?.classList.add('enter');
    main.querySelector('.spot-main')?.classList.add('anim');
    main.scrollTop = 0;
  } else {
    main.scrollTop = scroll;
  }
  // A game page takes on its catalog's accent colour (multi-catalog mode).
  main.setAttribute('style', V.pageAccent());
  sidebarEl.innerHTML = V.sidebar();
  restartSpotTimer();
}

/** Onboarding / chooser / student home. Re-renders keep focus and caret,
 *  since background events (catalog refreshes…) re-render while typing. */
let lastScreen = null;
let lastMode = null;
function renderScreen(mode) {
  const html = P.screen(mode);
  if (html === lastScreen) return;
  const active = document.activeElement;
  const focusId = screenEl.contains(active) ? active.id : null;
  const caret = focusId && typeof active.selectionStart === 'number' ? [active.selectionStart, active.selectionEnd] : null;
  const fresh = mode !== lastMode;
  screenEl.innerHTML = html;
  lastScreen = html;
  lastMode = mode;
  if (mode === 'player') PL.mount(screenEl);
  if (!fresh) screenEl.querySelector('.enter')?.classList.remove('enter');
  const el = focusId && document.getElementById(focusId);
  if (el) {
    el.focus();
    if (caret) try { el.setSelectionRange(...caret); } catch {}
  } else {
    screenEl.querySelector('input:not([type=hidden])')?.focus();
  }
}
function scheduleRender() {
  if (renderQueued) return;
  renderQueued = true;
  requestAnimationFrame(() => render());
}

function onRoute() {
  S.route = parseRoute();
  S.menuOpen = null;
  render({ enter: true });
  if (S.route.name === 'news' && !S.news.length && !S.newsLoading) loadNews();
}

/** Cheap in-place update for progress ticks (no re-render). */
function patchProgress(p) {
  const id = CSS.escape(p.gameId);
  const pct = V.overallPercent(p);
  document.querySelectorAll(`[data-prog-fill="${id}"]`).forEach((el) => (el.style.width = `${pct}%`));
  document.querySelectorAll(`[data-prog-text="${id}"]`).forEach((el) => (el.textContent = V.progressLabel(p)));
  document.querySelectorAll(`[data-prog-detail="${id}"]`).forEach((el) => (el.textContent = V.progressDetail(p)));
  document.querySelectorAll(`[data-prog-pct="${id}"]`).forEach((el) => (el.textContent = `${Math.floor(pct)}%`));
  document.querySelectorAll(`[data-prog-bar="${id}"]`).forEach((el) => el.classList.toggle('indeterminate', p.phase === 'downloading' && !p.total));
}

// ---------------------------------------------------------------- spotlight carousel

let spotTimer = null;
function restartSpotTimer() {
  clearTimeout(spotTimer);
  if (S.route.name !== 'home' || featured().length < 2) return;
  spotTimer = setTimeout(() => setSpot(S.spot + 1), V.SPOT_MS);
}
function setSpot(i) {
  const n = featured().length;
  if (!n) return;
  S.spot = ((i % n) + n) % n;
  const el = $('#spotlight');
  if (el) {
    el.outerHTML = V.spotlight();
    $('#spotlight .spot-main')?.classList.add('anim');
  }
  restartSpotTimer();
}
// Pause rotation while the pointer is over the spotlight.
main.addEventListener('mouseover', (e) => {
  if (e.target.closest('#spotlight')) {
    clearTimeout(spotTimer);
    document.querySelector('.spot-thumb.active .timer')?.style.setProperty('animation-play-state', 'paused');
  }
});
main.addEventListener('mouseout', (e) => {
  if (e.target.closest('#spotlight') && !e.relatedTarget?.closest?.('#spotlight')) {
    // Restart timer and its visual bar together.
    setSpot(S.spot);
  }
});

// ---------------------------------------------------------------- data loading

/** The config's branding with a single catalog (or keepBranding); a neutral
 *  theme once games come from several publishers. */
function applyBranding() {
  applyTheme(S.catalog && !S.catalog.branded ? {} : S.config?.theme);
}

async function loadConfig() {
  S.config = await invoke('get_config');
  applyBranding();
  document.title = S.config.name;
  $('#brand-name').textContent = S.config.name;
  const logo = $('#brand-logo');
  if (S.config.logo) {
    logo.classList.add('has-img');
    logo.innerHTML = `<img src="${esc(S.config.logo)}" alt="">`;
    logo.querySelector('img').addEventListener('error', () => {
      logo.classList.remove('has-img');
      logo.textContent = (S.config.name || '?')[0].toUpperCase();
    });
  } else {
    logo.classList.remove('has-img');
    logo.textContent = (S.config.name || '?')[0].toUpperCase();
  }
}

/** Profiles and who's signed in. Moving into admin mode picks up any
 *  waiting brainbox:// links; leaving it closes admin dialogs. */
async function loadSession() {
  const wasAdmin = isAdmin();
  const v = await invoke('get_session');
  S.profiles = v.profiles;
  S.session = v.session;
  S.assignments = await invoke('get_assignments');
  S.progress = await invoke('get_progress');
  if (wasAdmin && !isAdmin()) closeOverlay?.();
  if (S.player && (S.player.preview ? !isAdmin() : S.session.kind !== 'student')) closePlayer();
  if (!wasAdmin && isAdmin()) {
    lastInput = Date.now();
    takePendingLinks();
  }
  scheduleRender();
}

async function loadLibrary(initial = false) {
  const v = await invoke('get_library');
  S.library = v.library;
  S.running = new Map(v.running.map((r) => [r.gameId, r.version ?? null]));
  if (initial) for (const j of v.jobs) S.jobs.set(j.gameId, j);
}

// Game ids in the last catalog we compared against, to spot removals once
// even when loads overlap. Reset when the catalog source changes.
let listedIds = null;

async function loadCatalog(refresh, sourceId = null) {
  const before = new Set(updatesAvailable());
  S.catalogLoading = true;
  if (!S.catalog) scheduleRender();
  try {
    S.catalog = await invoke('get_catalog', { refresh, source: sourceId });
    S.catalogError = null;
  } catch (e) {
    S.catalogError = String(e);
  } finally {
    S.catalogLoading = false;
  }
  applyBranding();
  scheduleRender();
  // Tell the player when a game in their library is pulled from the catalog.
  if (S.catalog) {
    const listed = listedIds;
    const now = new Set(S.catalog.games.map((g) => g.id));
    listedIds = now;
    // Only for catalogs that loaded fine: a catalog being turned off, removed
    // or unreachable isn't a game being removed.
    const healthy = (id) => { const s = source(entry(id)?.sourceId); return s?.enabled && s.loaded && !s.offline; };
    for (const id of listed ? libraryIds().filter((id) => listed.has(id) && !now.has(id) && healthy(id)) : []) {
      const g = game(id);
      const builds = entry(id)?.installed || kept(id).length;
      toast({ title: `${g.name} was removed from ${multi() ? `“${sourceName(g.sourceId)}”` : 'the catalog'}`, sub: builds && g.kind !== 'web' ? "You can keep playing what's installed." : "It's no longer available.", g, ms: 8000 });
    }
  }
  // Announce new updates the user has to act on themselves.
  if (!S.library.settings.autoUpdate) {
    const fresh = updatesAvailable().filter((id) => !before.has(id));
    if (fresh.length === 1) toast({ title: 'Update available', sub: `${game(fresh[0]).name} v${catalogGame(fresh[0]).version}`, g: game(fresh[0]) });
    else if (fresh.length > 1) toast({ title: `${fresh.length} updates available`, sub: 'Open your library to update.' });
  }
}

async function loadNews() {
  if (!S.config?.rssUrl) return;
  S.newsLoading = true;
  if (S.route.name === 'news') scheduleRender();
  try {
    S.news = await invoke('get_news');
    S.newsError = null;
  } catch (e) {
    S.newsError = String(e);
  } finally {
    S.newsLoading = false;
    scheduleRender();
  }
}

// ---------------------------------------------------------------- actions

// ---------------------------------------------------------------- module player

function closePlayer() {
  PL.close();
  S.player = null;
}

async function openPlayer(id, preview) {
  if (S.player) closePlayer();
  S.player = { id, preview };
  render();
  try {
    const content = await invoke('load_module', { id });
    if (S.player?.id === id) S.player = { ...S.player, content };
  } catch (e) {
    if (S.player?.id === id) closePlayer();
    toast({ title: "Couldn't open this module", sub: String(e), kind: 'err', ms: 8000 });
  }
  render();
}

// ---------------------------------------------------------------- profiles & sign-in

const studentById = (id) => S.profiles?.students.find((s) => s.id === id);

function resetFlow() {
  return formModal({
    title: `Reset ${S.config?.name || 'Brainbox'}?`,
    text: `This erases the admin password and <b>every student profile, assignment and progress record</b> on this computer, then starts setup again. Catalogs you've added are kept. This can't be undone.<br><br>Type <b>RESET</b> to confirm.`,
    fields: [{ name: 'confirm', label: 'Confirmation', placeholder: 'RESET' }],
    ok: 'Erase and reset',
    danger: true,
    submit: async ({ confirm }) => {
      await invoke('reset_local_data', { confirm });
      S.onboard = { step: 0, password: '', confirm: '', students: [{ alias: '', firstName: '' }], error: '', busy: false };
      return true;
    },
  });
}

function adminSignIn() {
  return formModal({
    title: 'Parent / admin',
    text: 'Enter the admin password.',
    fields: [{ name: 'password', label: 'Password', type: 'password' }],
    ok: 'Unlock',
    extra: '<button type="button" class="link-btn" data-m="forgot">Forgot the password?</button>',
    onExtra: async (m, close) => {
      if (m !== 'forgot') return;
      close(undefined);
      if (await resetFlow()) toast({ title: `${S.config?.name || 'Brainbox'} was reset`, sub: 'Set it up again to continue.', kind: 'ok' });
    },
    submit: async ({ password }) => {
      const v = await invoke('sign_in_admin', { password });
      if (!ADMIN_ROUTES.includes(location.hash.replace(/^#\/?/, '').split('/')[0])) location.hash = '#/dashboard';
      return v;
    },
  });
}

function studentForm(s = null) {
  return formModal({
    title: s ? `Edit ${s.alias}` : 'Add a student',
    fields: [
      { name: 'alias', label: 'Display name', value: s?.alias, placeholder: 'e.g. Rocket', attrs: 'maxlength="32"' },
      { name: 'firstName', label: 'First name (optional)', value: s?.firstName, attrs: 'maxlength="40"' },
    ],
    ok: s ? 'Save' : 'Add student',
    submit: ({ alias, firstName }) => {
      const student = { alias, firstName: firstName || null };
      return s ? invoke('update_student', { id: s.id, student }) : invoke('add_student', { student });
    },
  });
}

/** Admin activity tracking for the inactivity lock. */
let lastInput = Date.now();
let lastTouch = 0;
function onUserInput() {
  lastInput = Date.now();
  if (isAdmin() && lastInput - lastTouch > 15000) {
    lastTouch = lastInput;
    invoke('touch_admin').catch(() => loadSession());
  }
}
for (const ev of ['pointerdown', 'pointermove', 'keydown', 'wheel']) document.addEventListener(ev, onUserInput, { capture: true, passive: true });
setInterval(() => {
  if (!isAdmin() || !S.profiles) return;
  if (Date.now() - lastInput > S.profiles.adminLockMinutes * 60000) {
    invoke('sign_out').finally(() => {
      loadSession();
      toast({ title: 'Admin mode locked', sub: `No activity for ${S.profiles.adminLockMinutes} minutes.` });
    });
  }
}, 5000);

const ob = () => S.onboard;
const forms = {
  'ob-password'() {
    const o = ob();
    if (o.password.length < 6) o.error = 'The password needs at least 6 characters.';
    else if (o.password !== o.confirm) o.error = "The passwords don't match.";
    else { o.error = ''; o.step = 2; }
    render();
  },
  async 'ob-finish'() {
    const o = ob();
    const students = o.students.map((s) => ({ alias: s.alias.trim(), firstName: s.firstName.trim() || null })).filter((s) => s.alias || s.firstName);
    if (!students.length) { o.error = 'Add at least one student. You can add more later.'; return render(); }
    if (students.some((s) => !s.alias)) { o.error = 'Every student needs a display name.'; return render(); }
    o.busy = true;
    o.error = '';
    render();
    try {
      await invoke('complete_onboarding', { password: o.password, students });
      S.onboard = { step: 0, password: '', confirm: '', students: [{ alias: '', firstName: '' }], error: '', busy: false };
      location.hash = '#/family';
      await loadSession();
      toast({ title: 'All set!', sub: allModules().length ? 'Next, assign some modules to your students.' : 'Next, add a catalog of learning modules.', kind: 'ok' });
    } catch (e) {
      o.busy = false;
      o.error = String(e);
      render();
    }
  },
};

const actions = {
  'ob-next'() { ob().step = 1; ob().error = ''; render(); },
  'ob-back'() { ob().step = Math.max(0, ob().step - 1); ob().error = ''; render(); },
  'ob-add-student'() {
    ob().students.push({ alias: '', firstName: '' });
    render();
    document.getElementById(`ob-a-${ob().students.length - 1}`)?.focus();
  },
  'ob-remove-student'({ i }) {
    if (ob().students.length > 1) ob().students.splice(Number(i), 1);
    render();
  },
  async 'pick-student'({ id }) {
    const s = studentById(id);
    if (!s) return;
    if (!s.hasPin) {
      await call('sign_in_student', { id, pin: null });
      return loadSession();
    }
    const ok = await formModal({
      title: `Hi, ${s.alias}!`,
      text: 'Enter your PIN.',
      fields: [{ name: 'pin', label: 'PIN', type: 'password', attrs: 'inputmode="numeric" maxlength="8"' }],
      ok: 'Go',
      submit: ({ pin }) => invoke('sign_in_student', { id, pin }),
    });
    if (ok) loadSession();
  },
  async 'pick-admin'() {
    if (await adminSignIn()) loadSession();
  },
  async 'sign-out'() {
    await invoke('sign_out');
    await loadSession();
  },
  async 'add-student'() {
    const s = await studentForm();
    if (s) toast({ title: `Added ${s.alias}`, kind: 'ok', ms: 3000 });
  },
  async 'edit-student'({ id }) {
    const s = studentById(id);
    if (s) await studentForm(s);
  },
  async 'set-pin'({ id }) {
    const s = studentById(id);
    if (!s) return;
    const done = await formModal({
      title: `${s.hasPin ? 'Change' : 'Set'} PIN for ${s.alias}`,
      text: `${esc(s.alias)} will enter this PIN to sign in.`,
      fields: [
        { name: 'pin', label: 'PIN (4–8 digits)', type: 'password', attrs: 'inputmode="numeric" maxlength="8"' },
        { name: 'pin2', label: 'Confirm PIN', type: 'password', attrs: 'inputmode="numeric" maxlength="8"' },
      ],
      submit: async ({ pin, pin2 }) => {
        if (pin !== pin2) throw "The PINs don't match.";
        await invoke('set_student_pin', { id, pin });
        return true;
      },
    });
    if (done) toast({ title: `PIN set for ${s.alias}`, kind: 'ok', ms: 3000 });
  },
  async 'clear-pin'({ id }) {
    const s = studentById(id);
    if (!s || !(await confirmModal({ title: `Clear ${s.alias}'s PIN?`, text: `${s.alias} will be able to sign in by picking their profile.`, ok: 'Clear PIN' }))) return;
    await call('set_student_pin', { id, pin: null });
  },
  async 'remove-student'({ id }) {
    const s = studentById(id);
    if (!s || !(await confirmModal({ title: `Remove ${s.alias}?`, text: 'Their profile is deleted from this computer. This can\'t be undone.', ok: 'Remove', danger: true }))) return;
    await call('remove_student', { id });
    toast({ title: `Removed ${s.alias}`, ms: 3000 });
  },
  /** Module page: choose which students have this module. */
  async 'assign-module'({ id }) {
    const m = catalogModule(id);
    const students = S.profiles?.students || [];
    if (!m) return;
    const before = new Set(assignedTo(id));
    const picked = await checklistModal({
      title: `Assign “${m.title}”`,
      text: 'Choose who should do this module.',
      groups: [{ items: students.map((s) => ({ id: s.id, label: s.alias, sub: s.firstName || '', lead: P.avatar(s, 'sm'), checked: before.has(s.id) })) }],
      empty: 'Add a student on the Family page first.',
    });
    if (!picked) return;
    const r = await applyAssignments((ids) => ({ studentIds: ids, moduleIds: [id] }), before, picked);
    if (r.added || r.removed) toast({ title: 'Assignments saved', sub: m.title, kind: 'ok', ms: 3000 });
  },
  /** Student page: choose which modules a student has. */
  async 'assign-student'({ id }) {
    const s = S.profiles?.students.find((x) => x.id === id);
    if (!s) return;
    const before = new Set(assignmentsOf(id).map((a) => a.id).filter((mid) => catalogModule(mid)));
    const groups = sources().filter((src) => src.enabled && src.loaded).map((src) => ({
      label: multi() ? src.name : '',
      items: allModules().filter((m) => m.sourceId === src.id).map((m) => ({
        id: m.id, label: m.title, sub: [M.TYPES[m.type]?.label, m.subject, m.ages && `Ages ${m.ages}`].filter(Boolean).join(' · '),
        lead: M.typeIcon(m), checked: before.has(m.id),
      })),
    }));
    const picked = await checklistModal({
      title: `Assign modules to ${s.alias}`,
      groups,
      empty: 'There are no modules yet. Add a catalog first.',
    });
    if (!picked) return;
    const r = await applyAssignments((ids) => ({ studentIds: [id], moduleIds: ids }), before, picked);
    if (r.added || r.removed) toast({ title: 'Assignments saved', sub: `${s.alias}: ${r.added ? `${r.added} added` : ''}${r.added && r.removed ? ', ' : ''}${r.removed ? `${r.removed} removed` : ''}`, kind: 'ok', ms: 3000 });
  },
  async unassign({ sid, mid }) {
    await call('unassign_modules', { studentIds: [sid], moduleIds: [mid] });
  },
  /** Student home: open an assigned module. */
  async 'open-assigned'({ id }) {
    if (!catalogModule(id)) return toast({ title: 'Not available right now', sub: 'Ask a grown-up to check the catalog.', kind: 'err' });
    await openPlayer(id, false);
  },
  async 'preview-module'({ id }) {
    await openPlayer(id, true);
  },
  'close-player'() {
    closePlayer();
    render();
  },
  async 'mark-done'() {
    await PL.report('markDone');
  },
  async 'change-password'() {
    const done = await formModal({
      title: 'Change admin password',
      fields: [
        { name: 'current', label: 'Current password', type: 'password' },
        { name: 'password', label: 'New password (at least 6 characters)', type: 'password' },
        { name: 'password2', label: 'Confirm new password', type: 'password' },
      ],
      submit: async ({ current, password, password2 }) => {
        if (password !== password2) throw "The new passwords don't match.";
        await invoke('change_admin_password', { current, password });
        return true;
      },
    });
    if (done) toast({ title: 'Admin password changed', kind: 'ok', ms: 3000 });
  },
  async install({ id }) {
    await call('install_game', { id });
  },
  async cancel({ id }) {
    await call('cancel_install', { id });
  },
  async play({ id, version }) {
    S.menuOpen = null;
    scheduleRender();
    await call('launch_game', { id, version: version || null });
    const g = game(id);
    if (g?.kind === 'web' && !g.opensInBrowser) return; // its window opens right away
    toast({ title: `Launching ${g?.name}${version ? ` v${version}` : ''}`, sub: g?.opensInBrowser ? 'Opening in your browser' : 'Have fun!', kind: 'ok', g, ms: 3000 });
  },
  async stop({ id }) {
    await call('stop_game', { id });
  },
  async add({ id }) {
    await call('add_to_library', { id });
    toast({ title: 'Added to library', sub: game(id)?.name, kind: 'ok', g: game(id), ms: 3000 });
  },
  async uninstall({ id }) {
    S.menuOpen = null;
    scheduleRender();
    const g = game(id);
    if (!(await confirmModal({ title: `Uninstall ${g.name}?`, text: `The game files${S.library.games[id]?.kept?.length ? ', including kept older versions,' : ''} will be deleted from this computer. ${g.orphan ? "This game is no longer available from its catalog, so you won't be able to install it again." : g.uncatalogued ? "You can reinstall it once its catalog is available again." : 'It stays in your library so you can reinstall it any time.'}`, ok: 'Uninstall', danger: true }))) return;
    await call('uninstall_game', { id });
    toast({ title: 'Uninstalled', sub: g.name, g });
  },
  async remove({ id }) {
    S.menuOpen = null;
    scheduleRender();
    const g = game(id);
    const installed = !!S.library.games[id]?.installed;
    if (!(await confirmModal({
      title: `Remove ${g.name} from your library?`,
      text: installed ? 'The game will also be uninstalled and its files deleted.' : 'You can add it back from the catalog later.',
      ok: 'Remove', danger: installed,
    }))) return;
    await call('remove_from_library', { id });
    if (!catalogGame(id)) location.hash = '#/library';
  },
  async 'open-folder'({ id, version }) {
    S.menuOpen = null;
    scheduleRender();
    await call('open_game_folder', { id, version: version || null });
  },
  async 'toggle-keep'({ id }) {
    const e = S.library.games[id];
    if (!e) return;
    e.keepVersions = !e.keepVersions;
    render();
    await call('set_keep_versions', { id, keep: e.keepVersions });
    if (e.keepVersions) toast({ title: 'Keeping previous versions', sub: `Older builds of ${game(id)?.name} will stay installed after updates.`, kind: 'ok', ms: 3500 });
  },
  async 'delete-version'({ id, version }) {
    const g = game(id);
    if (!(await confirmModal({ title: `Delete ${g?.name} v${version}?`, text: 'This older build will be removed from this computer. The current version is not affected.', ok: 'Delete', danger: true }))) return;
    await call('delete_version', { id, version });
    toast({ title: `Deleted v${version}`, sub: g?.name, g });
  },
  async 'delete-all-versions'({ id }) {
    const g = game(id);
    const n = S.library.games[id]?.kept?.length || 0;
    if (!n) return;
    if (!(await confirmModal({ title: `Delete ${n} previous ${n === 1 ? 'version' : 'versions'} of ${g?.name}?`, text: `${n === 1 ? 'The older build' : 'All older builds'} will be removed from this computer. The current version is not affected.`, ok: 'Delete', danger: true }))) return;
    await call('delete_all_versions', { id });
    toast({ title: 'Deleted previous versions', sub: g?.name, g });
  },
  async 'open-path'({ which }) {
    await call('open_path', { which });
  },
  async 'open-url'({ url }) {
    if (url) await call('open_url', { url });
  },
  async 'report-problem'({ id }) {
    S.menuOpen = null;
    await call('report_problem', { id });
  },
  async 'copy-diagnostics'() {
    const text = await call('get_diagnostics');
    if (await copyText(text)) toast({ title: 'Diagnostics copied', sub: 'Paste them into your message to the game\'s developer.', kind: 'ok' });
    else toast({ title: "Couldn't copy", sub: 'Open the log folder and attach the log file instead.', kind: 'err' });
  },
  menu({ menu }) {
    S.menuOpen = S.menuOpen === menu ? null : menu;
    render();
  },
  spot({ i }) {
    setSpot(Number(i));
  },
  shot({ id, i }) {
    const g = game(id);
    if (g?.screenshots?.length) lightbox(g.screenshots, Number(i));
  },
  async refresh() {
    await loadCatalog(true);
    const bad = sources().filter((s) => s.enabled && s.error);
    if (!sources().some((s) => s.enabled)) return;
    if (!bad.length) toast({ title: multi() ? 'Catalogs up to date' : 'Catalog up to date', kind: 'ok', ms: 2500 });
    else toast({ title: bad.length === 1 ? `Couldn't check ${bad[0].name}` : `Couldn't check ${bad.length} catalogs`, sub: bad.map((s) => s.error).join('\n'), kind: 'err', ms: 8000 });
  },
  'add-catalog'() {
    S.menuOpen = null;
    addCatalogFlow();
  },
  'import-catalogs'() {
    S.menuOpen = null;
    render();
    addCatalogFlow({ importing: true });
  },
  async 'export-catalogs'() {
    S.menuOpen = null;
    render();
    const path = await call('export_sources');
    toast({ title: 'Catalog list exported', sub: path, kind: 'ok', ms: 7000 });
  },
  async 'source-toggle'({ sid }) {
    const s = source(sid);
    if (!s) return;
    s.enabled = !s.enabled;
    render();
    await call('set_source_enabled', { id: sid, enabled: s.enabled }).catch(() => {});
    await loadCatalog(false);
  },
  async 'source-refresh'({ sid }) {
    await loadCatalog(true, sid);
    const s = source(sid);
    if (!s) return;
    if (s.error) toast({ title: `Couldn't check ${s.name}`, sub: s.error, kind: 'err', ms: 8000 });
    else toast({ title: `${s.name} is up to date`, kind: 'ok', ms: 2500 });
  },
  async 'source-remove'({ sid }) {
    const s = source(sid);
    if (!s) return;
    const ids = libraryIds().filter((id) => entry(id)?.sourceId === sid);
    const installed = ids.filter((id) => entry(id)?.installed).length;
    const text = ids.length
      ? (ids.length === 1
        ? `1 game from it is in your library. It stays there${installed ? ' and keeps working' : ''}, but won't get updates. Adding the catalog again reconnects it.`
        : `${ids.length} games from it are in your library. They stay there${installed ? ' (installed ones keep working)' : ''}, but won't get updates. Adding the catalog again reconnects them.`)
      : 'Its modules will no longer show up here. You can add it again later.';
    if (!(await confirmModal({ title: `Remove “${s.name}”?`, text, ok: 'Remove', danger: true }))) return;
    await call('remove_source', { id: sid });
    toast({ title: `Removed ${s.name}`, kind: 'ok', ms: 3000 });
  },
  'refresh-news'() {
    loadNews();
  },
  'dash-filter'({ id }) {
    S.dashStudent = id;
    render();
  },
  'dash-toggle'({ id }) {
    if (S.dashOpen.has(id)) S.dashOpen.delete(id);
    else S.dashOpen.add(id);
    render();
  },
  'mod-type'({ t }) {
    S.modType = t;
    render();
  },
  'lib-filter'({ f }) {
    S.libFilter = f;
    if (S.route.name === 'library') render();
  },
  async 'toggle-auto'() {
    const settings = { ...S.library.settings, autoUpdate: !S.library.settings.autoUpdate };
    S.library.settings = settings;
    render();
    await call('set_settings', { settings });
  },
  async 'toggle-auto-launcher'() {
    const settings = { ...S.library.settings, autoUpdateLauncher: S.library.settings.autoUpdateLauncher === false };
    S.library.settings = settings;
    render();
    await call('set_settings', { settings });
  },
  async 'check-update'() {
    const u = await call('check_launcher_update');
    if (u.phase === 'upToDate') toast({ title: `${S.config.name} is up to date`, sub: `Version ${u.current}`, kind: 'ok', ms: 2500 });
  },
  async 'download-update'() {
    await call('download_launcher_update');
  },
  async 'restart-update'() {
    if (S.running.size) {
      toast({ title: 'Close your games first', sub: 'Quit any running games, then restart the launcher to finish updating.', kind: 'err' });
      return;
    }
    await call('restart_to_update');
  },
  async 'reload-config'() {
    await call('reload_config');
  },
  'clear-history'() {
    S.history = [];
    render();
  },
  back() { history.back(); },
  forward() { history.forward(); },
  'win-min'() { appWindow.minimize(); },
  'win-max'() { appWindow.toggleMaximize(); },
  'win-close'() { appWindow.close(); },
};

document.addEventListener('click', (e) => {
  const actEl = e.target.closest('[data-action]');
  if (actEl) {
    e.preventDefault();
    e.stopPropagation();
    if (actEl.disabled) return;
    const fn = actions[actEl.dataset.action];
    if (fn) Promise.resolve(fn(actEl.dataset)).catch(() => {});
    return;
  }
  if (S.menuOpen && !e.target.closest('.menu')) {
    S.menuOpen = null;
    render();
  }
  const nav = e.target.closest('[data-href]');
  if (nav && !e.target.closest('a[href]')) location.hash = nav.dataset.href;
});

document.addEventListener('submit', (e) => {
  const f = e.target.closest('[data-form]');
  if (!f || !forms[f.dataset.form]) return;
  e.preventDefault();
  Promise.resolve(forms[f.dataset.form]()).catch(() => {});
});

// Onboarding fields write straight into the store (no re-render per key).
document.addEventListener('input', (e) => {
  const t = e.target;
  if (t.dataset.ob) S.onboard[t.dataset.ob] = t.value;
  else if (t.dataset.obStudent != null) S.onboard.students[Number(t.dataset.obStudent)][t.dataset.key] = t.value;
});

document.addEventListener('change', (e) => {
  if (e.target.dataset.change === 'lock-minutes') {
    call('set_admin_lock_minutes', { minutes: Number(e.target.value) }).catch(() => {});
  }
  if (e.target.dataset.change === 'mod-subject') {
    S.modSubject = e.target.value;
    render();
  }
  if (e.target.dataset.change === 'lib-sort') {
    S.libSort = e.target.value;
    render();
  }
  if (e.target.dataset.change === 'lib-source') {
    S.libSource = e.target.value;
    render();
  }
  if (e.target.dataset.change === 'keep-limit') {
    const { id } = e.target.dataset;
    const limit = e.target.value === '' ? null : Number(e.target.value);
    const before = S.library.games[id]?.kept?.length || 0;
    call('set_keep_limit', { id, limit }).then(() => {
      if (limit != null && before > limit) toast({ title: `Keeping up to ${limit} previous ${limit === 1 ? 'version' : 'versions'}`, sub: 'Older builds were deleted.', g: game(id) });
    }).catch(() => {});
  }
});

// Broken remote images fall back to the generated artwork underneath.
document.addEventListener('error', (e) => {
  const el = e.target;
  if (el.tagName !== 'IMG') return;
  const a = el.closest('.art');
  if (a) a.classList.add('broken');
  else el.classList.add('broken');
}, true);

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    if (closeOverlay) return closeOverlay();
    if (S.player && document.fullscreenElement == null) { closePlayer(); return render(); }
    if (S.menuOpen) { S.menuOpen = null; render(); }
  }
  if (isAdmin() && ((e.key === 'k' && (e.ctrlKey || e.metaKey)) || (e.key === '/' && document.activeElement.tagName !== 'INPUT'))) {
    e.preventDefault();
    $('#search-input').focus();
  }
  if (e.altKey && e.key === 'ArrowLeft') history.back();
  if (e.altKey && e.key === 'ArrowRight') history.forward();
});

// Mouse back/forward buttons.
document.addEventListener('mouseup', (e) => {
  if (e.button === 3) history.back();
  if (e.button === 4) history.forward();
});

// ---------------------------------------------------------------- search

const sInput = $('#search-input');
const sResults = $('#search-results');
function updateSearch() {
  const q = sInput.value;
  if (!q.trim()) { sResults.hidden = true; return; }
  sResults.innerHTML = M.searchResults(q);
  sResults.hidden = false;
}
sInput.addEventListener('input', updateSearch);
sInput.addEventListener('focus', updateSearch);
sInput.addEventListener('blur', () => setTimeout(() => (sResults.hidden = true), 150));
sInput.addEventListener('keydown', (e) => {
  const items = [...sResults.querySelectorAll('.search-item')];
  const cur = items.findIndex((x) => x.classList.contains('active'));
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    if (!items.length) return;
    const next = (cur + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length;
    items.forEach((x, i) => x.classList.toggle('active', i === next));
  } else if (e.key === 'Enter' && items[cur]) {
    location.hash = items[cur].getAttribute('href');
    sInput.value = '';
    sInput.blur();
  } else if (e.key === 'Escape') {
    sInput.value = '';
    sInput.blur();
  }
});
sResults.addEventListener('mousedown', (e) => {
  const a = e.target.closest('.search-item');
  if (a) {
    location.hash = a.getAttribute('href');
    sInput.value = '';
    sInput.blur();
  }
});

// ---------------------------------------------------------------- backend events

listen('install://progress', ({ payload: p }) => {
  const prev = S.jobs.get(p.gameId);
  if (ACTIVE_PHASES.has(p.phase)) {
    S.jobs.set(p.gameId, p);
    if (!prev || prev.phase !== p.phase) scheduleRender();
    else patchProgress(p);
    return;
  }
  S.jobs.delete(p.gameId);
  S.history.unshift({ ...p, at: Date.now() });
  S.history.length = Math.min(S.history.length, 25);
  const g = game(p.gameId) || { id: p.gameId, name: p.name };
  if (p.phase === 'done') toast({ title: p.isUpdate ? `${p.name} updated` : `${p.name} is ready to play`, sub: `Version ${p.version}`, kind: 'ok', g });
  if (p.phase === 'error') toast({ title: `Couldn't install ${p.name}`, sub: p.error, kind: 'err', ms: 9000 });
  scheduleRender();
});

listen('library://changed', async () => {
  await loadLibrary();
  scheduleRender();
});

listen('game://state', ({ payload }) => {
  if (payload.running) S.running.set(payload.gameId, payload.version ?? null);
  else S.running.delete(payload.gameId);
  if (!payload.running && payload.exitCode != null && payload.exitCode !== 0) {
    toast({ title: `${game(payload.gameId)?.name} closed unexpectedly`, sub: `Exit code ${payload.exitCode}`, kind: 'err' });
  }
  scheduleRender();
});

listen('catalog://changed', () => loadCatalog(false));

// A brainbox://add link was opened (the launcher was started by it, or it was
// already running).
listen('sources://add-request', () => {
  if (isAdmin()) takePendingLinks();
  else toast({ title: 'A catalog link is waiting', sub: 'Sign in as parent / admin to review it.', ms: 8000 });
});

listen('session://changed', () => loadSession());
listen('profiles://changed', () => loadSession());
listen('progress://changed', async () => {
  S.progress = await invoke('get_progress');
  PL.refreshStatus();
  scheduleRender();
});
listen('assignments://changed', async () => {
  S.assignments = await invoke('get_assignments');
  scheduleRender();
});

listen('launcher://update', ({ payload: u }) => {
  const prev = S.launcherUpdate;
  S.launcherUpdate = u;
  if (prev?.phase === u.phase && u.phase === 'downloading') {
    // Progress tick: patch in place.
    const pct = u.total ? Math.min(100, (u.downloaded / u.total) * 100) : 0;
    document.querySelectorAll('[data-lu-fill]').forEach((el) => (el.style.width = `${pct}%`));
    document.querySelectorAll('[data-lu-text]').forEach((el) => (el.textContent = V.launcherProgressText(u)));
    return;
  }
  if (u.phase === 'ready' && prev?.phase !== 'ready' && !u.enforced) {
    toast({ title: `${S.config.name} ${u.latest} is ready`, sub: 'Restart the launcher to update, or it will update next time you close it.', kind: 'ok', ms: 8000 });
  }
  scheduleRender();
});

listen('config://changed', async () => {
  await loadConfig();
  S.catalog = null;
  listedIds = null;
  S.news = [];
  render();
  await loadCatalog(true);
  loadNews();
});

// ---------------------------------------------------------------- boot

function initChrome() {
  document.querySelector('[data-action="back"]').innerHTML = icon('back');
  document.querySelector('[data-action="forward"]').innerHTML = icon('forward');
  document.querySelector('.search-ic').innerHTML = icon('search');
  document.querySelector('[data-action="win-min"]').innerHTML = icon('minimize');
  document.querySelector('[data-action="win-max"]').innerHTML = icon('maximize');
  document.querySelector('[data-action="win-close"]').innerHTML = icon('x');
}

async function boot() {
  initChrome();
  await loadConfig();
  for (const w of S.config.warnings || []) toast({ title: 'Config problem', sub: w, kind: 'err', ms: 10000 });
  await loadLibrary(true);
  await loadSession();
  S.launcherUpdate = await invoke('get_launcher_update');
  window.addEventListener('hashchange', onRoute);
  onRoute();
  await loadCatalog(true);
  loadNews();
  takePendingLinks();
}

window.addEventListener('error', (e) => logUi('error', `${e.message} (${e.filename}:${e.lineno})`));
window.addEventListener('unhandledrejection', (e) => logUi('error', `unhandled: ${e.reason?.stack || e.reason}`));

boot().catch((e) => {
  logUi('error', `failed to start: ${e?.stack || e}`);
  main.innerHTML = `<div class="page"><div class="empty"><h3>Failed to start</h3><p class="selectable">${esc(String(e))}</p></div></div>`;
});
