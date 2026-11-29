// Admin dashboard: how every student (or one) is doing. Pure render
// functions over S.profiles, S.assignments and S.progress.

import { icon } from './icons.js';
import { S, assignmentsOf, progressOf, catalogModule, needsGrading } from './store.js';
import { esc, ago } from './util.js';
import { avatar, displayName } from './people.js';
import { typeIcon, TYPES } from './modules.js';

const pct = (x) => `${Math.round((x || 0) * 100)}%`;

function duration(secs) {
  const m = Math.round((secs || 0) / 60);
  if (!secs) return '0 min';
  if (m < 1) return '< 1 min';
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} hr${m % 60 ? ` ${m % 60} min` : ''}`;
}

/** Everything the dashboard shows about one student. */
function summarise(s) {
  const assigned = assignmentsOf(s.id);
  const prog = assigned.map((a) => progressOf(s.id, a.id));
  const all = Object.values(S.progress[s.id] || {});
  const scores = all.map((p) => p.bestScore).filter((x) => x != null);
  const lastActive = Math.max(0, ...all.map((p) => Math.max(p.lastOpenedAt || 0, p.completedAt || 0)));
  return {
    s,
    assigned,
    completed: prog.filter((p) => p?.status === 'completed').length,
    inProgress: prog.filter((p) => p && p.status !== 'completed').length,
    avgScore: scores.length ? scores.reduce((a, b) => a + b, 0) / scores.length : null,
    time: all.reduce((n, p) => n + (p.timeSpentSecs || 0), 0),
    lastActive: lastActive || null,
  };
}

/** Recent things that happened, newest first. */
function activity(students, limit = 12) {
  const items = [];
  for (const s of students) {
    for (const [id, p] of Object.entries(S.progress[s.id] || {})) {
      const title = catalogModule(id)?.title || p.title;
      if (p.type === 'printable') {
        // Printables: handed in and graded, rather than "worked on".
        if (p.submittedAt && p.status === 'submitted') items.push({ at: p.submittedAt, s, id, title, type: p.type, text: 'handed in' });
        if (p.gradedAt && p.status !== 'completed') items.push({ at: p.gradedAt, s, id, title, type: p.type, text: p.lastScore != null ? `got ${pct(p.lastScore)} (to try again) on` : 'was given back' });
        if (p.completedAt) items.push({ at: p.completedAt, s, id, title, type: p.type, text: `completed${p.bestScore != null ? ` with ${pct(p.bestScore)}` : ''}`, done: true });
        if (!p.submittedAt && !p.gradedAt && p.status !== 'completed') items.push({ at: p.lastOpenedAt, s, id, title, type: p.type, text: 'started' });
        continue;
      }
      if (p.completedAt) items.push({ at: p.completedAt, s, id, title, type: p.type, text: `completed${p.bestScore != null ? ` with ${pct(p.bestScore)}` : ''}`, done: true });
      // An open after completing is a revisit; one before it is part of
      // the completion and not listed separately.
      if (p.status !== 'completed') items.push({ at: p.lastOpenedAt, s, id, title, type: p.type, text: p.progress > 0 ? `worked on (${pct(p.progress)})` : 'started' });
      else if (p.lastOpenedAt > p.completedAt) items.push({ at: p.lastOpenedAt, s, id, title, type: p.type, text: 'revisited' });
    }
  }
  return items.sort((a, b) => b.at - a.at).slice(0, limit);
}

function tile(label, value, sub = '') {
  return `<div class="dash-tile"><div class="k">${label}</div><div class="v">${value}</div>${sub ? `<div class="s">${sub}</div>` : ''}</div>`;
}

function emptyState(ic, title, text, extra = '') {
  return `<div class="empty-card"><div class="empty-ic">${icon(ic)}</div><h3>${esc(title)}</h3><p>${text}</p>${extra}</div>`;
}

function moduleRow(studentId, a) {
  const p = progressOf(studentId, a.id);
  const m = catalogModule(a.id);
  const status = !p ? '<span class="pill prog-none">Not started</span>'
    : p.status === 'completed' ? `<span class="pill prog-done">${icon('check')} Done</span>`
    : p.status === 'submitted' ? `<span class="pill prog-hand">${icon('clock')} Handed in</span>`
    : `<span class="pill prog-going">In progress${p.progress > 0 ? ` · ${pct(p.progress)}` : ''}</span>`;
  const bits = p ? [p.bestScore != null && `best ${pct(p.bestScore)}${p.attempts > 1 ? ` (${p.attempts} tries)` : ''}`, p.timeSpentSecs && duration(p.timeSpentSecs), `last ${ago(p.lastOpenedAt).toLowerCase()}`].filter(Boolean) : [`assigned ${ago(a.assignedAt).toLowerCase()}`];
  return `<div class="dash-mod">
    ${typeIcon(m || a)}
    <div class="grow"><div class="t">${esc(m?.title || a.title)}</div><div class="d">${esc(TYPES[a.type]?.label || '')} · ${bits.map(esc).join(' · ')}</div></div>
    ${status}
  </div>`;
}

function studentCard(x, open) {
  const { s, assigned, completed } = x;
  const ratio = assigned.length ? completed / assigned.length : 0;
  const body = !assigned.length
    ? `<div class="dash-empty-row">No modules assigned yet. <button class="link-btn" data-action="assign-student" data-id="${esc(s.id)}">Assign some</button></div>`
    : assigned.map((a) => moduleRow(s.id, a)).join('');
  return `<section class="dash-stu${open ? ' open' : ''}">
    <button class="dash-stu-head" data-action="dash-toggle" data-id="${esc(s.id)}" aria-expanded="${open}">
      ${avatar(s)}
      <div class="dash-who"><div class="t">${esc(s.alias)}</div><div class="d">${x.lastActive ? `Active ${esc(ago(x.lastActive).toLowerCase())}` : 'Not started yet'}</div></div>
      <div class="dash-meter" title="${completed} of ${assigned.length} completed">
        <div class="bar"><i style="width:${pct(ratio)}"></i></div>
        <span>${assigned.length ? `${completed}/${assigned.length} done` : 'Nothing assigned'}</span>
      </div>
      <div class="dash-num"><div class="v">${x.avgScore != null ? pct(x.avgScore) : '—'}</div><div class="k">Avg score</div></div>
      <div class="dash-num"><div class="v">${duration(x.time)}</div><div class="k">Time</div></div>
      <span class="chev">${icon('chevronDown')}</span>
    </button>
    ${open ? `<div class="dash-stu-body">${body}
      <div class="dash-stu-acts"><a class="btn sm ghost" href="#/student/${encodeURIComponent(s.id)}">Manage ${esc(s.alias)}</a>
        <button class="btn sm ghost" data-action="assign-student" data-id="${esc(s.id)}">${icon('plus')} Assign modules</button></div></div>` : ''}
  </section>`;
}

/** Printables handed in and waiting to be graded. */
function gradingHtml(students) {
  const items = needsGrading(students.map((s) => s.id));
  if (!items.length) return '';
  const byId = Object.fromEntries(students.map((s) => [s.id, s]));
  return `<div class="section-head"><h2>To grade</h2><span class="link" style="cursor:default">${items.length}</span></div>
    <ol class="dash-feed dash-grade">${items.map((x) => `<li>${avatar(byId[x.studentId], 'sm')}
      <div class="grow"><b>${esc(byId[x.studentId].alias)}</b> handed in <a href="#/module/${encodeURIComponent(x.id)}">${esc(catalogModule(x.id)?.title || x.title)}</a>
        <div class="when">${esc(ago(x.at))}</div></div>
      <button class="btn sm primary" data-action="grade" data-sid="${esc(x.studentId)}" data-mid="${esc(x.id)}">Grade</button></li>`).join('')}</ol>`;
}

export function dashboardPage() {
  const students = S.profiles?.students || [];
  const head = (extra = '') => `<div class="page-head"><div><h1>Dashboard</h1><div class="sub">How everyone is getting on.</div></div>${extra}</div>`;
  if (!students.length) {
    return `<div class="page">${head()}${emptyState('users', 'No students yet', 'Add a profile for each learner on the Family page.', '<a class="btn primary" href="#/family">Go to Family</a>')}</div>`;
  }
  const filter = students.some((s) => s.id === S.dashStudent) ? S.dashStudent : 'all';
  const shown = filter === 'all' ? students : students.filter((s) => s.id === filter);
  const xs = shown.map(summarise);
  const assigned = xs.reduce((n, x) => n + x.assigned.length, 0);
  const completed = xs.reduce((n, x) => n + x.completed, 0);
  const inProgress = xs.reduce((n, x) => n + x.inProgress, 0);
  const scores = xs.map((x) => x.avgScore).filter((v) => v != null);
  const time = xs.reduce((n, x) => n + x.time, 0);

  const chips = `<div class="seg dash-filter">
    <button class="${filter === 'all' ? 'on' : ''}" data-action="dash-filter" data-id="all">All students</button>
    ${students.map((s) => `<button class="${filter === s.id ? 'on' : ''}" data-action="dash-filter" data-id="${esc(s.id)}">${avatar(s, 'xs')}${esc(s.alias)}</button>`).join('')}
  </div>`;

  if (!assigned) {
    return `<div class="page">${head()}${chips}${emptyState('book', 'No modules assigned yet',
      `${filter === 'all' ? 'Your students have' : `${esc(shown[0].alias)} has`} nothing to work on yet. Pick modules from your catalogs and assign them.`,
      `<a class="btn primary" href="#/modules">Browse modules</a>`)}</div>`;
  }

  const feed = activity(shown);
  const feedHtml = feed.length
    ? `<ol class="dash-feed">${feed.map((e) => `<li class="${e.done ? 'done' : ''}">
        ${avatar(e.s, 'sm')}<div class="grow"><b>${esc(e.s.alias)}</b> ${esc(e.text)} <a href="#/module/${encodeURIComponent(e.id)}">${esc(e.title)}</a></div>
        <span class="when">${esc(ago(e.at))}</span></li>`).join('')}</ol>`
    : `<p class="dash-none">No progress yet. Activity shows up here once ${filter === 'all' ? 'a student opens' : `${esc(displayName(shown[0]))} opens`} an assigned module.</p>`;

  // Expanded cards: all of them for a single student, otherwise the ones opened.
  const isOpen = (id) => filter !== 'all' || S.dashOpen.has(id);
  return `<div class="page dash">
    ${head()}
    ${students.length > 1 ? chips : ''}
    <div class="dash-tiles">
      ${tile('Completed', `${completed}<small>/${assigned}</small>`, `${pct(completed / assigned)} of assigned modules`)}
      ${tile('In progress', inProgress, `${assigned - completed - inProgress} not started`)}
      ${tile('Average score', scores.length ? pct(scores.reduce((a, b) => a + b, 0) / scores.length) : '—', scores.length ? 'best score per scored module' : 'no quizzes taken yet')}
      ${tile('Time learning', duration(time), 'in Brainbox')}
    </div>
    <div class="dash-cols">
      <div><div class="section-head"><h2>Students</h2></div>${xs.map((x) => studentCard(x, isOpen(x.s.id))).join('')}</div>
      <aside>${gradingHtml(shown)}<div class="section-head"><h2>Recent activity</h2></div>${feedHtml}</aside>
    </div>
  </div>`;
}
