// Learning modules as the admin browses them: the Modules page (every enabled
// catalog), a module's detail page, and search. Pure render functions.

import { icon } from './icons.js';
import { S, sources, source, multi, modules, catalogModule, assignedTo } from './store.js';
import { esc, ago } from './util.js';
import { art, sourceIcon } from './views.js';
import { avatar } from './people.js';

export const TYPES = {
  article: { label: 'Article', plural: 'Articles', icon: 'book' },
  video: { label: 'Video', plural: 'Videos', icon: 'video' },
  quiz: { label: 'Quiz', plural: 'Quizzes', icon: 'quiz' },
  html: { label: 'Interactive', plural: 'Interactive', icon: 'sparkle' },
  external: { label: 'Web link', plural: 'Web links', icon: 'external' },
};

const plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`;

/** `art()` expects game-shaped objects. */
const artOf = (m) => ({ ...m, name: m.title });

export function typeChip(m, cls = '') {
  const t = TYPES[m.type] || { label: m.type, icon: 'info' };
  return `<span class="chip type-chip t-${esc(m.type)} ${cls}">${icon(t.icon)}${esc(t.label)}</span>`;
}

/** A type's icon in a tinted square (lists). */
export function typeIcon(m) {
  const t = TYPES[m.type] || { icon: 'info' };
  return `<span class="type-ic t-${esc(m.type)}">${icon(t.icon)}</span>`;
}

/** "Math · 8-10 · 5 min" */
function metaLine(m) {
  return [m.subject, m.ages && `Ages ${m.ages}`, m.estimatedMinutes && `${m.estimatedMinutes} min`].filter(Boolean).map(esc).join(' · ');
}

export function completionText(m) {
  const c = m.completion || {};
  switch (c.mode) {
    case 'view': return m.type === 'video' ? 'Watched to the end' : 'Read to the end';
    case 'score': return c.pass != null ? `Score ${Math.round(c.pass * 100)}% or more` : 'Finished';
    case 'reported': return 'When the module says it’s done';
    case 'manual': return 'Marked as done';
    default: return '—';
  }
}

export function moduleCard(m) {
  return `<div class="card mod-card" data-href="#/module/${encodeURIComponent(m.id)}">
    <div class="art-wrap" style="position:relative">
      ${art(artOf(m))}
      <div class="corner">${typeChip(m, 'glass')}</div>
    </div>
    <div class="body">
      <div class="name">${esc(m.title)}</div>
      <div class="meta"><span class="dev">${metaLine(m) || esc(source(m.sourceId)?.name || '')}</span>${assignedBadge(m)}</div>
    </div>
  </div>`;
}

function assignedBadge(m) {
  const n = assignedTo(m.id).length;
  return n ? `<span class="pill assigned" title="Assigned to ${n} student${n === 1 ? '' : 's'}">${icon('users')}${n}</span>` : '';
}

/** Module page sidebar: who has this module. */
function assignedCard(m) {
  const students = (S.profiles?.students || []).filter((s) => assignedTo(m.id).includes(s.id));
  return `<div class="side-card assigned-card"><div class="k">Assigned to</div>
    ${students.length
      ? students.map((s) => `<a class="who-row" href="#/student/${encodeURIComponent(s.id)}">${avatar(s, 'sm')}<span>${esc(s.alias)}</span></a>`).join('')
      : '<p class="muted">No one yet.</p>'}
  </div>`;
}

// ---------------------------------------------------------------- states

function emptyState(ic, title, text, extra = '') {
  return `<div class="empty"><div class="big">${icon(ic)}</div><h3>${esc(title)}</h3><p>${text}</p>${extra}</div>`;
}

function loading() {
  return `<div class="page"><div class="page-head"><div class="skel" style="width:200px;height:34px"></div></div>
    <div class="grid">${'<div><div class="skel" style="aspect-ratio:16/9"></div><div class="skel" style="height:14px;width:60%;margin-top:12px"></div></div>'.repeat(6)}</div></div>`;
}

function unreachable() {
  const errors = sources().filter((s) => s.enabled && s.error).map((s) => s.error);
  const err = errors.length ? errors.join('\n') : S.catalogError || '';
  return `<div class="page">${emptyState('wifiOff', multi() ? "Can't reach your catalogs" : "Can't reach the catalog",
    `Check your internet connection and try again.<br><code class="selectable" style="white-space:pre-line">${esc(err)}</code>`,
    `<button class="btn primary" data-action="refresh">${icon('refresh')} Try again</button>`)}</div>`;
}

function noCatalogs() {
  if (!S.config?.allowAddingCatalogs) {
    return `<div class="page">${emptyState('book', 'No catalog configured', 'This copy of Brainbox has no catalog set up.')}</div>`;
  }
  const off = sources().length > 0;
  return `<div class="page">${emptyState('book', off ? 'All catalogs are turned off' : 'Add your first catalog',
    off ? 'Turn a catalog back on in Settings to see its modules.'
      : `Catalogs are lists of learning modules that anyone can publish. Open a <code>${esc(S.config.protocol)}://add</code> link, or paste a catalog address here.`,
    off ? `<a class="btn primary" href="#/settings">${icon('settings')} Open settings</a>`
      : `<button class="btn primary" data-action="add-catalog">${icon('plus')} Add a catalog</button>`)}</div>`;
}

function offlineBanner() {
  const off = sources().filter((s) => s.enabled && (s.offline || (!s.loaded && s.error)));
  if (!off.length || !sources().some((s) => s.enabled && s.loaded)) return '';
  const what = off.length === 1 ? `${esc(off[0].name)} is offline` : `${off.length} catalogs are offline`;
  return `<div class="offline-banner">${icon('wifiOff')} ${what} <span>Showing the last saved ${off.length === 1 ? 'copy' : 'copies'}.</span>
    <button class="btn sm ghost" data-action="refresh">${icon('refresh')} Retry</button></div>`;
}

// ---------------------------------------------------------------- modules page

/** Modules matching the page filters. */
function filtered() {
  return modules().filter((m) => (S.modType === 'all' || m.type === S.modType) && (S.modSubject === 'all' || m.subject === S.modSubject));
}

function toolbar(all) {
  const types = Object.keys(TYPES).filter((t) => all.some((m) => m.type === t));
  const subjects = [...new Set(all.map((m) => m.subject).filter(Boolean))].sort();
  const seg = (v, label, n) => `<button class="${S.modType === v ? 'on' : ''}" data-action="mod-type" data-t="${v}">${label} <span class="n">${n}</span></button>`;
  return `<div class="toolbar">
    <div class="seg">${seg('all', 'All', all.length)}${types.map((t) => seg(t, TYPES[t].plural, all.filter((m) => m.type === t).length)).join('')}</div>
    ${subjects.length > 1 ? `<select class="select" data-change="mod-subject"><option value="all">All subjects</option>${subjects.map((s) => `<option${S.modSubject === s ? ' selected' : ''}>${esc(s)}</option>`).join('')}</select>` : ''}
  </div>`;
}

function catalogSections(list) {
  return sources().filter((s) => s.enabled).map((s) => {
    const mine = list.filter((m) => m.sourceId === s.id);
    const head = `<div class="section-head src-head">
        <h2>${sourceIcon(s, 'src-ic lg')}<span>${esc(s.name)}</span>${s.publisher && s.publisher !== s.name ? `<span class="pub">${esc(s.publisher)}</span>` : ''}</h2>
        ${s.loaded ? `<span class="link" style="cursor:default">${plural(s.moduleCount, 'module')}</span>` : ''}</div>`;
    if (!s.loaded) {
      return `<section class="section">${head}<div class="notice danger">${icon('wifiOff')}<div class="grow"><div class="t">Couldn't load this catalog</div><div class="s selectable">${esc(s.error || '')}</div></div><button class="btn sm" data-action="source-refresh" data-sid="${esc(s.id)}">${icon('refresh')} Retry</button></div></section>`;
    }
    if (!mine.length) return `<section class="section">${head}<p class="src-empty">${S.modType === 'all' && S.modSubject === 'all' ? 'No modules in this catalog yet.' : 'Nothing here matches the filter.'}</p></section>`;
    return `<section class="section">${head}${s.description ? `<p class="src-desc">${esc(s.description)}</p>` : ''}<div class="grid">${mine.map(moduleCard).join('')}</div></section>`;
  }).join('');
}

export function modulesPage() {
  if (!S.catalog) return S.catalogLoading ? loading() : unreachable();
  if (!sources().some((s) => s.enabled)) return noCatalogs();
  if (!sources().some((s) => s.enabled && s.loaded)) return S.catalogLoading ? loading() : unreachable();
  const all = modules();
  const head = `<div class="page-head"><div><h1>Modules</h1><p class="sub">Everything in your catalogs. Open a module to assign it.</p></div>
    ${S.config?.allowAddingCatalogs ? `<button class="btn ghost" data-action="add-catalog">${icon('plus')} Add catalog</button>` : ''}</div>`;
  if (!all.length) {
    return `${offlineBanner()}<div class="page">${head}${emptyState('book', 'No modules yet', `${multi() ? 'Your catalogs are' : 'The catalog is'} empty. New modules show up here when the publisher adds them.`)}</div>`;
  }
  const list = filtered();
  const body = multi()
    ? catalogSections(list)
    : list.length
      ? `<div class="grid">${list.map(moduleCard).join('')}</div>`
      : `<p class="src-empty">Nothing matches the filter.</p>`;
  return `${offlineBanner()}<div class="page">${head}${toolbar(all)}<div class="mod-list">${body}</div></div>`;
}

// ---------------------------------------------------------------- module page

export function modulePage(id) {
  const m = catalogModule(id);
  if (!m) {
    if (!S.catalog && S.catalogLoading) return loading();
    return `<div class="page">${emptyState('book', 'Module not found', 'It may have been removed from its catalog, or its catalog is turned off.', `<a class="btn ghost" href="#/modules">Back to modules</a>`)}</div>`;
  }
  const src = source(m.sourceId);
  const kv = (k, v) => (v ? `<div class="kv"><span class="k">${k}</span><span class="v">${v}</span></div>` : '');
  const preview = m.type === 'external'
    ? `<button class="btn ghost lg" data-action="open-url" data-url="${esc(m.entry || '')}"${m.entry ? '' : ' disabled'}>${icon('external')} Open link</button>`
    : `<button class="btn ghost lg" disabled title="The module player is coming in a later update">${icon('play')} Preview</button>`;
  const open = `<button class="btn primary lg" data-action="assign-module" data-id="${esc(m.id)}">${icon('users')} Assign</button>${preview}`;
  return `<div class="game-hero">${art(artOf(m), { fs: '140px' })}<button class="btn subtle back" data-action="back">${icon('back')} Back</button></div>
    <div class="game-top">
      <div class="game-title">
        <div><h1>${esc(m.title)}</h1>
          <div class="by">${typeChip(m)}${metaLine(m) ? `<span>${metaLine(m)}</span>` : ''}</div></div>
      </div>
      <div class="action-bar">
        <div class="acts">${open}</div>
        <div class="stats">
          <div class="stat"><div class="k">Completed when</div><div class="v">${esc(completionText(m))}</div></div>
          ${m.estimatedMinutes ? `<div class="stat"><div class="k">Time</div><div class="v">About ${m.estimatedMinutes} min</div></div>` : ''}
          ${src ? `<div class="stat"><div class="k">Catalog</div><div class="v">${esc(src.name)}</div></div>` : ''}
        </div>
      </div>
    </div>
    <div class="game-body">
      <div>
        ${m.entryError ? `<div class="notice danger">${icon('alert')}<div class="grow"><div class="t">This module can't be opened</div><div class="s selectable">${esc(m.entryError)}</div></div></div>` : ''}
        <div class="block"><h2>About this module</h2><div class="prose selectable">${esc(m.description || 'No description.')}</div></div>
        ${m.tags?.length ? `<div class="block"><h2>Tags</h2><div class="tags">${m.tags.map((t) => `<span class="chip">${esc(t)}</span>`).join('')}</div></div>` : ''}
      </div>
      <aside>
        ${assignedCard(m)}
        <div class="side-card">
          ${kv('Type', esc(TYPES[m.type]?.label || m.type))}
          ${kv('Subject', esc(m.subject || ''))}
          ${kv('Ages', esc(m.ages || ''))}
          ${kv('Author', esc(m.author || ''))}
          ${kv('Version', m.version ? `<code>${esc(m.version)}</code>` : '')}
          ${kv('Module id', `<code class="selectable">${esc(m.moduleId)}</code>`)}
          ${src?.fetchedAt ? kv('Catalog synced', esc(ago(src.fetchedAt))) : ''}
        </div>
        ${m.entry ? `<div class="side-card entry-card"><div class="k">Entry</div><code class="selectable">${esc(m.entry.startsWith('data:') ? '(inline)' : m.entry)}</code></div>` : ''}
      </aside>
    </div>`;
}

// ---------------------------------------------------------------- search

export function searchResults(q) {
  const ql = q.trim().toLowerCase();
  const hits = modules()
    .filter((m) => [m.title, m.subject, m.description, TYPES[m.type]?.label, ...(m.tags || [])].some((s) => s && s.toLowerCase().includes(ql)))
    .slice(0, 6);
  if (!hits.length) return `<div class="search-empty">No modules match “${esc(q)}”</div>`;
  return hits.map((m, i) => `<a class="search-item${i === 0 ? ' active' : ''}" href="#/module/${encodeURIComponent(m.id)}">
    ${art(artOf(m), { cls: 'thumb', fs: '12px' })}
    <div class="meta"><div class="t">${esc(m.title)}</div><div class="s">${esc(TYPES[m.type]?.label || '')}${multi() ? ` · ${esc(source(m.sourceId)?.name || '')}` : m.subject ? ` · ${esc(m.subject)}` : ''}</div></div>
  </a>`).join('');
}
