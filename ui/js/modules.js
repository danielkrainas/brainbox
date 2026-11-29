// Learning modules as the admin browses them: the Modules page (every enabled
// catalog's courses and modules), course and module detail pages, and search.
// Pure render functions.

import { icon } from './icons.js';
import { S, sources, source, multi, modules, catalogModule, assignedTo, courses, catalogCourse, courseModules, courseStatus, isFollowing, progressOf, printableState } from './store.js';
import { esc, ago, bytes } from './util.js';
import { art, sourceIcon } from './views.js';
import { avatar } from './people.js';

export const TYPES = {
  article: { label: 'Article', plural: 'Articles', icon: 'book' },
  video: { label: 'Video', plural: 'Videos', icon: 'video' },
  quiz: { label: 'Quiz', plural: 'Quizzes', icon: 'quiz' },
  html: { label: 'Interactive', plural: 'Interactive', icon: 'sparkle' },
  external: { label: 'Web link', plural: 'Web links', icon: 'external' },
  printable: { label: 'Printable', plural: 'Printables', icon: 'printer' },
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
    case 'graded': return c.pass != null ? `Graded ${Math.round(c.pass * 100)}% or more` : 'A grown-up grades it';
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

/** "4 modules · about 35 min" */
function courseMeta(c) {
  const ms = courseModules(c);
  const mins = ms.reduce((t, m) => t + (m.estimatedMinutes || 0), 0);
  return [plural(c.modules.length, 'module'), c.subject, c.ages && `Ages ${c.ages}`, mins && `about ${mins} min`].filter(Boolean).map(esc).join(' · ');
}

/** Students who follow a course (`full`), and who only have some or all
 *  of its modules (`part`). */
function courseStudents(c) {
  const all = S.profiles?.students || [];
  const st = all.map((s) => ({ s, following: isFollowing(s.id, c.id), ...courseStatus(s.id, c) }));
  return { full: st.filter((x) => x.following), part: st.filter((x) => !x.following && x.assigned) };
}

export function courseCard(c) {
  const n = courseStudents(c).full.length;
  return `<div class="card mod-card course-card" data-href="#/course/${encodeURIComponent(c.id)}">
    <div class="art-wrap" style="position:relative">
      ${art(artOf(c))}
      <div class="corner"><span class="chip type-chip t-course glass">${icon('layers')}Course</span></div>
    </div>
    <div class="body">
      <div class="name">${esc(c.title)}</div>
      <div class="meta"><span class="dev">${courseMeta(c)}</span>${n ? `<span class="pill assigned" title="Assigned to ${n} student${n === 1 ? '' : 's'}">${icon('users')}${n}</span>` : ''}</div>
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
  const row = (s) => {
    if (m.type !== 'printable') return `<a class="who-row" href="#/student/${encodeURIComponent(s.id)}">${avatar(s, 'sm')}<span>${esc(s.alias)}</span></a>`;
    // Printables: where each student is, and grading.
    const p = progressOf(s.id, m.id);
    const st = printableState(p);
    const sub = { done: `Done${p?.bestScore != null ? ` · ${pctText(p.bestScore)}` : ''}`, handedIn: 'Handed in', returned: `Returned · ${pctText(p?.lastScore)}`, todo: 'Not handed in' }[st];
    return `<div class="who-row grade-row"><a href="#/student/${encodeURIComponent(s.id)}">${avatar(s, 'sm')}<span>${esc(s.alias)}</span></a>
      <span class="muted${st === 'handedIn' ? ' hot' : ''}">${esc(sub)}</span>
      <button class="btn sm ${st === 'handedIn' ? 'primary' : 'ghost'}" data-action="grade" data-sid="${esc(s.id)}" data-mid="${esc(m.id)}">${st === 'done' ? 'Regrade' : 'Grade'}</button></div>`;
  };
  return `<div class="side-card assigned-card"><div class="k">Assigned to</div>
    ${students.length ? students.map(row).join('') : '<p class="muted">No one yet.</p>'}
  </div>`;
}

const pctText = (v) => (v == null ? '—' : `${Math.round(v * 100)}%`);

/** Printables: open the sheet or the answer key to print. */
function printableCard(m) {
  return `<div class="side-card pr-card"><div class="k">Printable${m.points ? ` · out of ${m.points}` : ''}</div>
    <div class="pr-acts">
      <button class="btn sm ghost" data-action="open-printable" data-id="${esc(m.id)}">${icon('printer')} Open printable</button>
      ${m.hasAnswerKey ? `<button class="btn sm ghost" data-action="open-printable" data-id="${esc(m.id)}" data-key="1">${icon('check')} Answer key</button>` : '<span class="muted">No answer key in the catalog.</span>'}
    </div>
    <p class="muted">Only you can open the answer key. Students hand in their sheet, then you grade it here or on their page.</p>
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

/** Courses shown on the Modules page: only with no type filter, matching the subject filter. */
function shownCourses() {
  if (S.modType !== 'all') return [];
  return courses().filter((c) => S.modSubject === 'all' || c.subject === S.modSubject || courseModules(c).some((m) => m.subject === S.modSubject));
}

function courseRow(list) {
  return list.length ? `<div class="sub-head">Courses</div><div class="grid">${list.map(courseCard).join('')}</div><div class="sub-head">Modules</div>` : '';
}

function catalogSections(list) {
  const cs = shownCourses();
  return sources().filter((s) => s.enabled).map((s) => {
    const mine = list.filter((m) => m.sourceId === s.id);
    const myCourses = cs.filter((c) => c.sourceId === s.id);
    const head = `<div class="section-head src-head">
        <h2>${sourceIcon(s, 'src-ic lg')}<span>${esc(s.name)}</span>${s.publisher && s.publisher !== s.name ? `<span class="pub">${esc(s.publisher)}</span>` : ''}</h2>
        ${s.loaded ? `<span class="link" style="cursor:default">${plural(s.moduleCount, 'module')}</span>` : ''}</div>`;
    if (!s.loaded) {
      return `<section class="section">${head}<div class="notice danger">${icon('wifiOff')}<div class="grow"><div class="t">Couldn't load this catalog</div><div class="s selectable">${esc(s.error || '')}</div></div><button class="btn sm" data-action="source-refresh" data-sid="${esc(s.id)}">${icon('refresh')} Retry</button></div></section>`;
    }
    if (!mine.length) return `<section class="section">${head}<p class="src-empty">${S.modType === 'all' && S.modSubject === 'all' ? 'No modules in this catalog yet.' : 'Nothing here matches the filter.'}</p></section>`;
    return `<section class="section">${head}${s.description ? `<p class="src-desc">${esc(s.description)}</p>` : ''}${courseRow(myCourses)}<div class="grid">${mine.map(moduleCard).join('')}</div></section>`;
  }).join('');
}

export function modulesPage() {
  if (!S.catalog) return S.catalogLoading ? loading() : unreachable();
  if (!sources().some((s) => s.enabled)) return noCatalogs();
  if (!sources().some((s) => s.enabled && s.loaded)) return S.catalogLoading ? loading() : unreachable();
  const all = modules();
  const head = `<div class="page-head"><div><h1>Modules</h1><p class="sub">Everything in your catalogs. Open a course or a module to assign it.</p></div>
    ${S.config?.allowAddingCatalogs ? `<button class="btn ghost" data-action="add-catalog">${icon('plus')} Add catalog</button>` : ''}</div>`;
  if (!all.length) {
    return `${offlineBanner()}<div class="page">${head}${emptyState('book', 'No modules yet', `${multi() ? 'Your catalogs are' : 'The catalog is'} empty. New modules show up here when the publisher adds them.`)}</div>`;
  }
  const list = filtered();
  const body = multi()
    ? catalogSections(list)
    : list.length
      ? `${courseRow(shownCourses())}<div class="grid">${list.map(moduleCard).join('')}</div>`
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
  const course = m.courseId ? catalogCourse(m.courseId) : null;
  const kv = (k, v) => (v ? `<div class="kv"><span class="k">${k}</span><span class="v">${v}</span></div>` : '');
  const preview = `<button class="btn ghost lg" data-action="preview-module" data-id="${esc(m.id)}"${m.entryError ? ' disabled' : ''}>${icon('play')} Preview</button>`;
  const open = `<button class="btn primary lg" data-action="assign-module" data-id="${esc(m.id)}">${icon('users')} Assign</button>${preview}`;
  return `<div class="game-hero">${art(artOf(m), { fs: '140px' })}<button class="btn subtle back" data-action="back">${icon('back')} Back</button></div>
    <div class="game-top">
      <div class="game-title">
        <div><h1>${esc(m.title)}</h1>
          <div class="by">${typeChip(m)}${metaLine(m) ? `<span>${metaLine(m)}</span>` : ''}</div>
          ${course ? `<a class="part-of" href="#/course/${encodeURIComponent(course.id)}">${icon('layers')} Part of <b>${esc(course.title)}</b> · ${course.modules.indexOf(m.id) + 1} of ${course.modules.length}</a>` : ''}</div>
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
        ${m.type === 'printable' ? printableCard(m) : ''}
        ${assignedCard(m)}
        <div class="side-card">
          ${kv('Type', esc(TYPES[m.type]?.label || m.type))}
          ${course ? kv('Course', `<a href="#/course/${encodeURIComponent(course.id)}">${esc(course.title)}</a>`) : ''}
          ${kv('Subject', esc(m.subject || ''))}
          ${kv('Ages', esc(m.ages || ''))}
          ${kv('Author', esc(m.author || ''))}
          ${kv('Version', m.version ? `<code>${esc(m.version)}</code>` : '')}
          ${kv('Module id', `<code class="selectable">${esc(m.moduleId)}</code>`)}
          ${src?.fetchedAt ? kv('Catalog synced', esc(ago(src.fetchedAt))) : ''}
        </div>
        ${m.package ? packageCard(m) : ''}
        ${m.entry && m.type !== 'printable' ? `<div class="side-card entry-card"><div class="k">${m.package ? 'Entry in package' : 'Entry'}</div><code class="selectable">${esc(m.entry.startsWith('data:') ? '(inline)' : m.entry)}</code></div>` : ''}
      </aside>
    </div>`;
}

/**
 * A packaged module's download state as { text, kind, action? } (null for
 * modules without a package): kind is 'ok', 'busy', 'warn' or 'err'.
 */
export function packageState(m) {
  if (!m?.package) return null;
  const s = S.packages[m.id];
  if (!s) return { text: 'Checking…', kind: 'busy' };
  switch (s.state) {
    case 'ready': return { text: `Downloaded · ${bytes(s.bytes)} on this computer`, kind: 'ok' };
    case 'downloading': {
      const pct = s.total ? ` · ${Math.min(100, Math.round((s.done / s.total) * 100))}%` : '';
      return { text: `Downloading${pct}`, kind: 'busy' };
    }
    case 'failed': return { text: `Download failed: ${s.error}`, kind: 'err', action: 'Try again' };
    default: return { text: 'Not downloaded yet. It downloads when the module is assigned or opened.', kind: 'warn', action: 'Download now' };
  }
}

function packageCard(m) {
  const st = packageState(m);
  return `<div class="side-card entry-card pkg-card">
    <div class="k">Package${m.packageSize ? ` · ${esc(bytes(m.packageSize))}` : ''}</div>
    <code class="selectable">${esc(m.package)}</code>
    <div class="pkg-state ${st.kind}">${st.kind === 'busy' ? '<span class="spinner sm"></span>' : st.kind === 'ok' ? icon('check') : icon('alert')}<span>${esc(st.text)}</span></div>
    ${st.action ? `<button class="btn sm ghost" data-action="download-package" data-id="${esc(m.id)}">${icon('download')} ${esc(st.action)}</button>` : ''}
  </div>`;
}

// ---------------------------------------------------------------- course page

export function coursePage(id) {
  const c = catalogCourse(id);
  if (!c) {
    if (!S.catalog && S.catalogLoading) return loading();
    return `<div class="page">${emptyState('layers', 'Course not found', 'It may have been removed from its catalog, or its catalog is turned off.', `<a class="btn ghost" href="#/modules">Back to modules</a>`)}</div>`;
  }
  const src = source(c.sourceId);
  const ms = courseModules(c);
  const kv = (k, v) => (v ? `<div class="kv"><span class="k">${k}</span><span class="v">${v}</span></div>` : '');
  const { full, part } = courseStudents(c);
  const who = (xs, sub) => xs.map((x) => `<a class="who-row" href="#/student/${encodeURIComponent(x.s.id)}">${avatar(x.s, 'sm')}<span>${esc(x.s.alias)}</span><span class="muted">${sub(x)}</span></a>`).join('');
  const steps = ms.length
    ? `<ol class="course-steps">${ms.map((m, i) => `<li><a class="course-step" href="#/module/${encodeURIComponent(m.id)}">
        <span class="n">${i + 1}</span>${typeIcon(m)}
        <span class="grow"><span class="t">${esc(m.title)}</span><span class="s">${[TYPES[m.type]?.label, m.estimatedMinutes && `${m.estimatedMinutes} min`].filter(Boolean).map(esc).join(' · ')}</span></span>
        ${icon('forward')}</a></li>`).join('')}</ol>`
    : '<p class="muted">This course has no modules yet.</p>';
  return `<div class="game-hero">${art(artOf(c), { fs: '140px' })}<button class="btn subtle back" data-action="back">${icon('back')} Back</button></div>
    <div class="game-top">
      <div class="game-title">
        <div><h1>${esc(c.title)}</h1>
          <div class="by"><span class="chip type-chip t-course">${icon('layers')}Course</span><span>${courseMeta(c)}</span></div></div>
      </div>
      <div class="action-bar">
        <div class="acts"><button class="btn primary lg" data-action="assign-course" data-id="${esc(c.id)}"${ms.length ? '' : ' disabled'}>${icon('users')} Assign course</button></div>
        <div class="stats">
          <div class="stat"><div class="k">Completed when</div><div class="v">Every module is done</div></div>
          ${src ? `<div class="stat"><div class="k">Catalog</div><div class="v">${esc(src.name)}</div></div>` : ''}
        </div>
      </div>
    </div>
    <div class="game-body">
      <div>
        ${c.description ? `<div class="block"><h2>About this course</h2><div class="prose selectable">${esc(c.description)}</div></div>` : ''}
        <div class="block"><h2>Modules</h2>${steps}</div>
        ${c.tags?.length ? `<div class="block"><h2>Tags</h2><div class="tags">${c.tags.map((t) => `<span class="chip">${esc(t)}</span>`).join('')}</div></div>` : ''}
      </div>
      <aside>
        <div class="side-card assigned-card"><div class="k">Assigned to</div>
          ${full.length || part.length
            ? who(full, (x) => `${x.done} of ${x.total} done`) + who(part, (x) => `${x.assigned} of ${x.total} assigned, not following`)
            : '<p class="muted">No one yet.</p>'}
        </div>
        <div class="side-card">
          ${kv('Subject', esc(c.subject || ''))}
          ${kv('Ages', esc(c.ages || ''))}
          ${kv('Author', esc(c.author || ''))}
          ${kv('Course id', `<code class="selectable">${esc(c.courseId)}</code>`)}
        </div>
      </aside>
    </div>`;
}

// ---------------------------------------------------------------- search

export function searchResults(q) {
  const ql = q.trim().toLowerCase();
  const match = (xs) => xs.some((s) => s && s.toLowerCase().includes(ql));
  const cs = courses().filter((c) => match([c.title, c.subject, c.description, ...(c.tags || [])])).slice(0, 3);
  const hits = modules()
    .filter((m) => match([m.title, m.subject, m.description, m.courseTitle, TYPES[m.type]?.label, ...(m.tags || [])]))
    .slice(0, 6 - cs.length);
  if (!hits.length && !cs.length) return `<div class="search-empty">Nothing matches “${esc(q)}”</div>`;
  return cs.map((c, i) => `<a class="search-item${i === 0 ? ' active' : ''}" href="#/course/${encodeURIComponent(c.id)}">
    ${art(artOf(c), { cls: 'thumb', fs: '12px' })}
    <div class="meta"><div class="t">${esc(c.title)}</div><div class="s">Course · ${plural(c.modules.length, 'module')}</div></div>
  </a>`).join('') + hits.map((m, i) => `<a class="search-item${i === 0 && !cs.length ? ' active' : ''}" href="#/module/${encodeURIComponent(m.id)}">
    ${art(artOf(m), { cls: 'thumb', fs: '12px' })}
    <div class="meta"><div class="t">${esc(m.title)}</div><div class="s">${esc(TYPES[m.type]?.label || '')}${multi() ? ` · ${esc(source(m.sourceId)?.name || '')}` : m.subject ? ` · ${esc(m.subject)}` : ''}</div></div>
  </a>`).join('');
}
