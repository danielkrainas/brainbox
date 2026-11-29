// Pure render functions: state in, HTML string out.

import { icon } from './icons.js';
import { S } from './store.js';
import { esc, cssUrl, hashHue, initials, bytes, ago, niceDate, platformName } from './util.js';

// ---------------------------------------------------------------- pieces

/** Artwork with graceful fallback: banner → blurred icon → generated gradient. */
export function art(g, { cls = '', prefer = 'banner', fs, fallback } = {}) {
  const hue = hashHue(g?.moduleId || g?.id || g?.name || '');
  const style = `--h:${hue}${fs ? `;--fs:${fs}` : ''}`;
  let inner = '';
  const banner = prefer === 'banner' ? g?.banner : null;
  if (banner) {
    inner = `<img src="${esc(banner)}" alt="" loading="lazy" draggable="false">`;
  } else if (g?.icon) {
    inner = `<div class="art-iconbg" style="background-image:${cssUrl(g.icon)}"></div><img class="art-icon" src="${esc(g.icon)}" alt="" loading="lazy" draggable="false">`;
  }
  return `<div class="art ${cls}" style="${style}"><div class="art-fallback">${fallback ?? esc(initials(g?.name))}</div>${inner}</div>`;
}

/** Square icon art (sidebar, toasts). */
export function iconArt(g, cls = '', fs = '11px') {
  const hue = hashHue(g?.moduleId || g?.id || '');
  const inner = g?.icon ? `<img src="${esc(g.icon)}" alt="" draggable="false" style="object-fit:cover">` : '';
  return `<div class="art ${cls}" style="--h:${hue};--fs:${fs}"><div class="art-fallback">${esc(initials(g?.name))}</div>${inner}</div>`;
}

function emptyState(ic, title, text, extra = '') {
  return `<div class="empty"><div class="big">${icon(ic)}</div><h3>${esc(title)}</h3><p>${text}</p>${extra}</div>`;
}

// ---------------------------------------------------------------- catalogs (sources)

/** A catalog's icon: its image, or its initial on its accent color. */
export function sourceIcon(src, cls = 'src-ic') {
  const name = src?.name || '?';
  const style = src?.accent ? ` style="--src:${esc(src.accent)}"` : ` style="--src:hsl(${hashHue(src?.id || name)} 45% 42%)"`;
  return `<span class="${cls}"${style}>${src?.icon ? `<img src="${esc(src.icon)}" alt="" draggable="false">` : esc(name[0].toUpperCase())}</span>`;
}

// ---------------------------------------------------------------- launcher self-update

const luPct = (u) => (u?.total ? Math.min(100, (u.downloaded / u.total) * 100) : 0);
export function launcherProgressText(u) {
  return u.total ? `${bytes(u.downloaded)} of ${bytes(u.total)} · ${Math.floor(luPct(u))}%` : bytes(u.downloaded);
}
function launcherBar(u) {
  return `<div class="bar${u.total ? '' : ' indeterminate'}"><i data-lu-fill style="width:${luPct(u)}%"></i></div>`;
}

/** Small card above Settings in the sidebar. */
function launcherSideBox() {
  const u = S.launcherUpdate;
  if (!u || u.enforced) return '';
  const name = esc(S.config?.name || 'Brainbox');
  if (u.phase === 'downloading') {
    return `<a class="side-dl" href="#/settings"><div class="row"><b>Updating ${name}</b><span>v${esc(u.latest)}</span></div>${launcherBar(u)}</a>`;
  }
  if (u.phase === 'ready') {
    return `<div class="side-upd"><div class="row">${icon('sparkle')}<div class="grow"><b>${name} v${esc(u.latest)}</b><span>Ready to install</span></div></div>
      <button class="btn update sm block" data-action="restart-update">${icon('update')} Restart to update</button></div>`;
  }
  if (u.phase === 'available') {
    const btn = u.blocked
      ? (u.page ? `<button class="btn ghost sm block" data-action="open-url" data-url="${esc(u.page)}">${icon('external')} Get it</button>` : '')
      : `<button class="btn ghost sm block" data-action="download-update">${icon('download')} Download</button>`;
    return `<div class="side-upd"><div class="row">${icon('sparkle')}<div class="grow"><b>${name} v${esc(u.latest)}</b><span>Update available</span></div></div>${btn}</div>`;
  }
  return '';
}

/** Blocking screen shown while Brainbox is below minimumVersion. */
export function updateGate() {
  const u = S.launcherUpdate;
  if (!u?.enforced) return '';
  const name = esc(S.config?.name || 'Brainbox');
  let body;
  if (u.blocked) {
    body = `<p class="gate-err">${esc(u.blocked)}</p>
      <div class="acts">${u.page ? `<button class="btn primary" data-action="open-url" data-url="${esc(u.page)}">${icon('external')} Download v${esc(u.latest)}</button>` : ''}</div>`;
  } else if (u.phase === 'ready') {
    body = `<div class="acts"><button class="btn update" data-action="restart-update">${icon('update')} Restart and update</button></div>`;
  } else if (u.phase === 'error') {
    body = `<p class="gate-err">${esc(u.error)}</p>
      <div class="acts"><button class="btn primary" data-action="check-update">${icon('refresh')} Try again</button></div>`;
  } else {
    body = `<div class="gate-prog"><div class="row"><span>Downloading v${esc(u.latest)}</span><span data-lu-text>${esc(launcherProgressText(u))}</span></div>${launcherBar(u)}</div>`;
  }
  return `<div class="modal gate-modal" role="alertdialog">
    <div class="gate-ic">${icon('update')}</div>
    <h3>Update required</h3>
    <p>This version of ${name} (v${esc(u.current)}) is no longer supported. Version ${esc(u.latest)} is needed to keep opening modules.</p>
    ${u.notes ? `<div class="gate-notes selectable">${esc(u.notes)}</div>` : ''}
    ${body}
  </div>`;
}

function launcherUpdateRow(row) {
  const u = S.launcherUpdate;
  if (!u || u.phase === 'disabled') {
    return row('App updates', `Not configured. Add <code>"updateUrl"</code> to <code>launcher.json</code> to enable self-updates.`);
  }
  const checked = u.checkedAt ? ` · checked ${esc(ago(u.checkedAt).toLowerCase())}` : '';
  let line, btn = `<button class="btn sm ghost" data-action="check-update"${u.phase === 'checking' || u.phase === 'downloading' ? ' disabled' : ''}>${icon('refresh')} Check now</button>`;
  switch (u.phase) {
    case 'checking': line = 'Checking…'; break;
    case 'upToDate': line = `<span style="color:var(--play)">Up to date</span> — v${esc(u.current)}${checked}`; break;
    case 'available':
      line = `<span style="color:var(--warn)">v${esc(u.latest)} available</span> — you have v${esc(u.current)}${u.blocked ? `<br>${esc(u.blocked)}` : ''}`;
      if (!u.blocked) btn = `<button class="btn sm update" data-action="download-update">${icon('download')} Download</button>`;
      else if (u.page) btn = `<button class="btn sm ghost" data-action="open-url" data-url="${esc(u.page)}">${icon('external')} Download page</button>`;
      break;
    case 'downloading': line = `Downloading v${esc(u.latest)} — <span data-lu-text>${esc(launcherProgressText(u))}</span>`; break;
    case 'ready':
      line = `<span style="color:var(--warn)">v${esc(u.latest)} ready</span> — installs when you restart or close Brainbox`;
      btn = `<button class="btn sm update" data-action="restart-update">${icon('update')} Restart now</button>`;
      break;
    case 'error': line = `<span style="color:var(--danger)">Update check failed</span> — ${esc(u.error)}`; break;
    default: line = `v${esc(u.current)}`;
  }
  const notes = u.notes && (u.phase === 'available' || u.phase === 'ready') ? `<div class="lu-notes selectable">${esc(u.notes)}</div>` : '';
  return row('App updates', `${line}${u.source ? `<br><code class="selectable">${esc(u.source)}</code>` : ''}${notes}`, btn);
}

// ---------------------------------------------------------------- sidebar

export function sidebar() {
  const r = S.route;
  const nav = (name, ic, label, active = r.name === name) =>
    `<a class="nav-item${active ? ' active' : ''}" href="#/${name}">${icon(ic)}<span>${label}</span></a>`;
  return `<nav class="nav">
      ${nav('dashboard', 'chart', 'Dashboard')}
      ${nav('family', 'users', 'Family')}
      ${nav('modules', 'book', 'Modules', ['modules', 'module', 'course'].includes(r.name))}
      ${S.config?.rssUrl ? nav('news', 'news', 'News') : ''}
    </nav>
    <div class="side-list"></div>
    <div class="side-footer">
      ${launcherSideBox()}
      ${nav('settings', 'settings', 'Settings')}
      <button class="nav-item" data-action="sign-out" title="Lock admin mode and return to the start screen">${icon('lock')}<span>Lock admin</span></button>
    </div>`;
}

// ---------------------------------------------------------------- news

function newsCard(n, i, all, feature = false) {
  const g = { id: n.title, name: n.title, banner: n.image };
  return `<button class="news-card${feature ? ' news-feature' : ''}" data-action="open-url" data-url="${esc(n.link || '')}">
    ${art(g, { fs: feature ? '64px' : '30px', fallback: icon('news', 'news-glyph') })}
    <div class="nb"><span class="date">${esc(niceDate(n.date))}</span><h3>${esc(n.title)}</h3>${n.summary ? `<p>${esc(n.summary)}</p>` : ''}</div>
  </button>`;
}

export function newsPage() {
  const head = `<div class="page-head"><div><h1>News</h1><div class="sub">Updates from the team</div></div>
    <button class="btn ghost sm" data-action="refresh-news">${icon('refresh')} Refresh</button></div>`;
  if (!S.config?.rssUrl) return `<div class="page">${head}${emptyState('news', 'No news feed', 'This copy of Brainbox has no news feed configured.')}</div>`;
  if (S.newsLoading && !S.news.length) {
    return `<div class="page">${head}<div class="skel" style="height:300px;margin-bottom:24px"></div><div class="news-grid">${'<div class="skel" style="height:280px"></div>'.repeat(3)}</div></div>`;
  }
  if (!S.news.length) {
    return `<div class="page">${head}${emptyState(S.newsError ? 'wifiOff' : 'news', S.newsError ? "Couldn't load news" : 'No news yet', S.newsError ? `<code class="selectable">${esc(S.newsError)}</code>` : 'Check back later.')}</div>`;
  }
  const [first, ...rest] = S.news;
  return `<div class="page">${head}${newsCard(first, 0, S.news, true)}<div class="news-grid">${rest.map((n) => newsCard(n)).join('')}</div></div>`;
}

// ---------------------------------------------------------------- settings

export function settingsPage() {
  const c = S.config;
  const cat = S.catalog;
  const autoLauncher = S.settings?.autoUpdateLauncher !== false;
  const row = (t, d, right = '') => `<div class="set-row"><div class="l"><div class="t">${t}</div>${d ? `<div class="d">${d}</div>` : ''}</div>${right}</div>`;

  return `<div class="page settings">
    <div class="page-head"><div><h1>Settings</h1></div></div>

    <section class="set-group"><h2>Updates</h2>
      ${launcherUpdateRow(row)}
      ${S.launcherUpdate && S.launcherUpdate.phase !== 'disabled' ? row('Download updates automatically', 'New versions of Brainbox download in the background and install the next time you restart or close it.',
        `<button class="toggle${autoLauncher ? ' on' : ''}" data-action="toggle-auto-launcher" role="switch" aria-checked="${autoLauncher}"></button>`) : ''}
      ${row('News feed', c?.rssUrl ? `<code class="selectable">${esc(c.rssUrl)}</code>` : 'Not configured')}
    </section>

    ${catalogsGroup(cat)}

    <section class="set-group"><h2>Storage</h2>
      ${row('Brainbox data', `Profiles, assignments, progress and catalog copies live here.<br><code class="selectable">${esc(c?.dataDir)}</code>`,
        `<button class="btn sm ghost" data-action="open-path" data-which="data">${icon('folder')} Open</button>`)}
      ${packagesRow(row)}
    </section>

    ${syncGroup(row)}

    <section class="set-group"><h2>Backup</h2>
      ${row('Export a backup', 'Saves profiles, the admin password, assignments, progress and your catalog list to a file in Downloads. Keep it private: it has your students\' names and progress.',
        `<button class="btn sm ghost" data-action="export-backup">${icon('download')} Export</button>`)}
      ${row('Restore a backup', 'Replaces everything on this computer with a backup file. You\'ll sign in again with the backup\'s admin password.',
        `<button class="btn sm ghost" data-action="restore-backup">${icon('upload')} Restore…</button>`)}
    </section>

    <section class="set-group"><h2>Configuration</h2>
      ${row('Loaded from', `<code class="selectable">${esc(c?.source)}</code>${c?.warnings?.length ? `<br><span style="color:var(--warn)">${c.warnings.map(esc).join('<br>')}</span>` : ''}`,
        `<button class="btn sm ghost" data-action="reload-config">${icon('refresh')} Reload</button>`)}
      ${row('Override file', `Put a <code>launcher.json</code> here to point Brainbox at a different catalog:<br><code class="selectable">${esc(c?.userConfigPath || '')}</code>`,
        `<button class="btn sm ghost" data-action="open-path" data-which="config">${icon('folder')} Open</button>`)}
    </section>

    <section class="set-group"><h2>Help</h2>
      ${row('Diagnostics', 'Copies the Brainbox version, platform, catalogs and recent log, for a bug report.',
        `<button class="btn sm ghost" data-action="copy-diagnostics">${icon('copy')} Copy</button>`)}
      ${row('Log files', 'What Brainbox has been doing, including any errors.',
        `<button class="btn sm ghost" data-action="open-path" data-which="logs">${icon('folder')} Open</button>`)}
    </section>

    <section class="set-group"><h2>About</h2>
      ${row(esc(c?.name), `${c?.tagline ? esc(c.tagline) + '<br>' : ''}Version ${esc(c?.appVersion)} · ${esc(platformName(c?.platform))}`)}
      ${row('Built on Toybox', 'Brainbox grew out of Toybox, an open-source launcher for sharing early game builds.')}
    </section>
  </div>`;
}

/** Settings → Storage: downloaded module packages, and cleaning up. */
function packagesRow(row) {
  const s = S.pkgStorage;
  if (!s) return '';
  const n = (k, w) => `${k} ${w}${k === 1 ? '' : 's'}`;
  const desc = s.count || s.unusedCount
    ? `${n(s.count, 'package')} · ${bytes(s.bytes)}.${s.unusedBytes ? ` ${bytes(s.unusedBytes)} of that is old versions or modules no longer in your catalogs.` : ' All of it is in use.'}`
    : 'None yet. Modules that ship as a zip are downloaded here so they work offline.';
  return row('Downloaded modules', `${desc} Unused copies are also removed automatically after catalogs refresh.`,
    s.unusedBytes ? `<button class="btn sm ghost" data-action="clean-packages">${icon('trash')} Clean up</button>` : '');
}

/** Settings → Progress sharing (anonymous events to a parent platform). */
function syncGroup(row) {
  const s = S.sync;
  const what = 'Each event has only: a random student ID (no names), the module, its catalog address, the score or completion, and the time.';
  if (!s?.endpoint) {
    return `<section class="set-group"><h2>Progress sharing</h2>
      ${row('Share progress with a parent platform', `Off. When on, Brainbox sends anonymous progress events to an address you choose. ${what}`,
        `<button class="btn sm ghost" data-action="sync-setup">Turn on…</button>`)}
    </section>`;
  }
  const last = s.lastSuccess ? `last sent ${esc(ago(s.lastSuccess).toLowerCase())}` : 'nothing sent yet';
  const status = s.lastError
    ? `<span style="color:var(--danger)">Couldn't send</span> — ${esc(s.lastError)}<br>${s.pending} waiting · ${last}`
    : `<span style="color:var(--play)">${s.pending ? `${s.pending} waiting` : 'All sent'}</span> · ${last}`;
  return `<section class="set-group"><h2>Progress sharing</h2>
    ${row('Sharing progress', `On — sending to <code class="selectable">${esc(s.endpoint)}</code><br>${what}`,
      `<div class="row-acts"><button class="btn sm ghost" data-action="sync-setup">Change</button><button class="btn sm ghost" data-action="sync-off">Turn off</button></div>`)}
    ${row('Status', status, `<button class="btn sm ghost" data-action="sync-now"${s.pending ? '' : ' disabled'}>${icon('upload')} Send now</button>`)}
  </section>`;
}

/** Settings → Catalogs: every source, with on/off, check, remove. */
function catalogsGroup(cat) {
  const c = S.config;
  const allow = !!c?.allowAddingCatalogs;
  const list = cat?.sources || [];
  const status = (s) => {
    if (!s.enabled) return '<span class="muted">Turned off</span>';
    if (!s.loaded) return s.error ? `<span style="color:var(--danger)">Couldn't load</span> — ${esc(s.error)}` : 'Loading…';
    if (s.offline) return `<span style="color:var(--warn)">Offline</span> — using copy from ${esc(ago(s.fetchedAt).toLowerCase())}`;
    return `<span style="color:var(--play)">Up to date</span> — checked ${esc(ago(s.lastChecked || s.fetchedAt).toLowerCase())}`;
  };
  const rows = list.map((s) => {
    const meta = [s.publisher && s.publisher !== s.name ? `by ${esc(s.publisher)}` : '', s.loaded ? `${s.moduleCount} module${s.moduleCount === 1 ? '' : 's'}` : '', s.catalogVersion ? `version <code>${esc(s.catalogVersion)}</code>` : '', s.fromConfig ? 'built in' : ''].filter(Boolean).join(' · ');
    return `<div class="set-row src-row${s.enabled ? '' : ' off'}">
      ${sourceIcon(s, 'src-ic xl')}
      <div class="l"><div class="t">${esc(s.name)}</div>
        <div class="d">${meta ? `${meta}<br>` : ''}${status(s)}<br><code class="selectable">${esc(s.url)}</code></div></div>
      <div class="src-acts">
        ${s.website ? `<button class="btn sm icon ghost" data-action="open-url" data-url="${esc(s.website)}" title="Website">${icon('external')}</button>` : ''}
        <button class="btn sm icon ghost" data-action="source-refresh" data-sid="${esc(s.id)}" title="Check now"${s.enabled ? '' : ' disabled'}>${icon('refresh')}</button>
        ${s.fromConfig ? '' : `<button class="btn sm icon ghost danger-h" data-action="source-remove" data-sid="${esc(s.id)}" title="Remove catalog">${icon('trash')}</button>`}
        <button class="toggle${s.enabled ? ' on' : ''}" data-action="source-toggle" data-sid="${esc(s.id)}" role="switch" aria-checked="${s.enabled}" title="${s.enabled ? 'Turn off' : 'Turn on'}"></button>
      </div>
    </div>`;
  }).join('');
  const empty = list.length ? '' : `<div class="set-row"><div class="l"><div class="d">No catalogs yet.${allow ? ' Add one with the button above, or open a catalog link.' : ''}</div></div></div>`;
  const head = `<div class="set-head"><h2>Catalogs</h2><div class="acts">
      ${list.length ? `<button class="btn sm ghost" data-action="refresh">${icon('refresh')} Check all</button>` : ''}
      ${allow ? `<div class="menu-wrap"><button class="btn sm ghost icon" data-action="menu" data-menu="catalogs" title="Import or export">${icon('more')}</button>
        ${S.menuOpen === 'catalogs' ? `<div class="menu"><button data-action="import-catalogs">${icon('download')} Import a catalog list…</button><button data-action="export-catalogs"${list.length ? '' : ' disabled'}>${icon('folder')} Export catalog list</button></div>` : ''}</div>
        <button class="btn sm primary" data-action="add-catalog">${icon('plus')} Add catalog</button>` : ''}
    </div></div>`;
  const note = allow ? `<div class="set-note">Publishers can share a link like <code class="selectable">${esc(c.protocol)}://add?url=https://example.com/catalog.json</code> — clicking it offers to add their catalog here.</div>` : '';
  return `<section class="set-group">${head}${rows}${empty}${note}</section>`;
}
