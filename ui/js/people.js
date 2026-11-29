// Profiles & sign-in screens: first-run onboarding, the chooser, the student
// home, and the admin "Family" page. Pure render functions like views.js.

import { icon } from './icons.js';
import { S, isFollowing, assignmentsOf, catalogModule, catalogCourse, groupByCourse, source, unavailableReason, multi, progressOf } from './store.js';
import { esc, hashHue, initials, ago } from './util.js';
import { art } from './views.js';
import { TYPES, typeChip, typeIcon, packageState } from './modules.js';
import { playerScreen } from './player.js';

export const LOCK_CHOICES = [5, 10, 15, 30, 60];

export const displayName = (s) => s?.firstName || s?.alias || 'Student';

export function avatar(s, cls = '') {
  return `<div class="avatar ${cls}" style="--h:${hashHue(s?.id || s?.alias || '')}" aria-hidden="true">${esc(initials(s?.alias))}</div>`;
}

/** Which full-window screen to show instead of the admin shell, if any. */
export function screenMode() {
  if (!S.profiles) return 'loading';
  if (!S.profiles.setupComplete) return 'onboarding';
  if (S.player) return 'player';
  if (S.session.kind === 'student' && currentStudent()) return 'student';
  if (S.session.kind === 'admin') return null;
  return 'chooser';
}

export const currentStudent = () => S.profiles?.students.find((s) => s.id === S.session.id) || null;

export function screen(mode) {
  switch (mode) {
    case 'onboarding': return onboarding();
    case 'player': return playerScreen();
    case 'student': return studentHome();
    case 'chooser': return chooser();
    default: return `<div class="scr-center"><span class="spinner"></span></div>`;
  }
}

// ---------------------------------------------------------------- onboarding

function obSteps() {
  const labels = ['Welcome', 'Admin password', 'Students'];
  return `<ol class="ob-steps">${labels.map((l, i) => `<li class="${i === S.onboard.step ? 'on' : i < S.onboard.step ? 'done' : ''}">${esc(l)}</li>`).join('')}</ol>`;
}

function obError() {
  return S.onboard.error ? `<p class="form-err selectable" role="alert">${esc(S.onboard.error)}</p>` : '';
}

function onboarding() {
  const o = S.onboard;
  const name = esc(S.config?.name || 'Brainbox');
  let body;
  if (o.step === 0) {
    body = `<h1>Welcome to ${name}</h1>
      <p class="lead">Set things up once and your family can start learning. Everything stays on this computer: no accounts, no sign-ups.</p>
      <ul class="ob-points">
        <li>${icon('check')}<span><b>You're the admin.</b> A password keeps assigning modules and viewing progress for grown-ups.</span></li>
        <li>${icon('check')}<span><b>Each learner gets a profile.</b> They pick it from the start screen. PINs are optional.</span></li>
      </ul>
      <div class="ob-acts"><button class="link-btn" data-action="restore-backup">Restoring from a backup?</button><button class="btn primary lg" data-action="ob-next">Get started</button></div>`;
  } else if (o.step === 1) {
    body = `<h1>Create an admin password</h1>
      <p class="lead">You'll need it to manage students, add catalogs and see progress.</p>
      <form class="form" data-form="ob-password" autocomplete="off">
        <label class="field"><span>Password</span><input class="input" id="ob-pw" type="password" data-ob="password" value="${esc(o.password)}" minlength="6" required></label>
        <label class="field"><span>Confirm password</span><input class="input" id="ob-pw2" type="password" data-ob="confirm" value="${esc(o.confirm)}" required></label>
        <p class="hint">At least 6 characters. If you forget it, you can reset ${name}, which erases profiles and progress on this computer.</p>
        ${obError()}
        <div class="ob-acts"><button type="button" class="btn ghost" data-action="ob-back">Back</button><button class="btn primary lg">Continue</button></div>
      </form>`;
  } else {
    const rows = o.students.map((s, i) => `<div class="ob-student">
        ${avatar({ id: `new-${i}`, alias: s.alias || '?' })}
        <label class="field"><span>Display name</span><input class="input" id="ob-a-${i}" data-ob-student="${i}" data-key="alias" value="${esc(s.alias)}" placeholder="e.g. Rocket" maxlength="32"></label>
        <label class="field"><span>First name <em>(optional)</em></span><input class="input" id="ob-f-${i}" data-ob-student="${i}" data-key="firstName" value="${esc(s.firstName)}" maxlength="40"></label>
        <button type="button" class="btn icon subtle" data-action="ob-remove-student" data-i="${i}" title="Remove"${o.students.length === 1 ? ' disabled' : ''}>${icon('x')}</button>
      </div>`).join('');
    body = `<h1>Who will be learning?</h1>
      <p class="lead">Add a profile for each student. You can add more, rename them, or set PINs later.</p>
      <form class="form" data-form="ob-finish" autocomplete="off">
        <div class="ob-students">${rows}</div>
        <button type="button" class="btn ghost sm" data-action="ob-add-student">${icon('plus')} Add another student</button>
        ${obError()}
        <div class="ob-acts"><button type="button" class="btn ghost" data-action="ob-back">Back</button><button class="btn primary lg"${o.busy ? ' disabled' : ''}>${o.busy ? '<span class="spinner"></span> Setting up…' : 'Finish setup'}</button></div>
      </form>`;
  }
  return `<div class="scr-center"><div class="ob-card enter">${obSteps()}${body}</div></div>`;
}

// ---------------------------------------------------------------- chooser

function chooser() {
  const students = S.profiles.students;
  const tiles = students.length
    ? `<div class="chooser-grid">${students.map((s) => `<button class="who" data-action="pick-student" data-id="${esc(s.id)}">
          ${avatar(s, 'xl')}<span class="who-name">${esc(s.alias)}</span>${s.hasPin ? `<span class="who-lock" title="Has a PIN">${icon('lock')}</span>` : ''}
        </button>`).join('')}</div>`
    : `<div class="empty"><h3>No student profiles yet</h3><p>Sign in as admin to add one.</p></div>`;
  return `<div class="scr-center"><div class="chooser enter">
      <h1>Who's learning today?</h1>
      ${tiles}
      <button class="btn ghost admin-entry" data-action="pick-admin">${icon('shield')} Parent / admin</button>
    </div></div>`;
}

// ---------------------------------------------------------------- student home

const NEW_FOR = 3 * 86400; // "New" badge for this long after assigning

const pct = (x) => `${Math.round((x || 0) * 100)}%`;

/** "12 min", "1 hr 5 min" */
function duration(secs) {
  const m = Math.round((secs || 0) / 60);
  if (m < 1) return secs ? 'under a minute' : '';
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} hr${m % 60 ? ` ${m % 60} min` : ''}`;
}

/** An assigned module as a card: the live catalog entry, or its snapshot. */
function assignedCard(studentId, a, next = false) {
  const m = catalogModule(a.id);
  const p = progressOf(studentId, a.id);
  const done = p?.status === 'completed';
  const shown = m ? { ...m, name: m.title } : { id: a.id, name: a.title, type: a.type };
  const fresh = !p && Date.now() / 1000 - a.assignedAt < NEW_FOR;
  const meta = done
    ? `Done${p.bestScore != null ? ` · ${pct(p.bestScore)}` : ''}`
    : p?.status === 'submitted' ? 'Handed in · waiting to be checked'
    : p?.gradedAt ? `Checked · ${pct(p.lastScore ?? 0)} · try again`
    : p?.attempts ? `Best so far ${pct(p.bestScore)}`
    : [m?.subject || a.subject, m?.estimatedMinutes && `${m.estimatedMinutes} min`].filter(Boolean).map(esc).join(' · ');
  return `<button class="card stu-card${m ? '' : ' unavailable'}${done ? ' done' : ''}" data-action="open-assigned" data-id="${esc(a.id)}">
    <div class="art-wrap" style="position:relative">
      ${art(shown)}
      <div class="corner">${typeChip(shown, 'glass')}</div>
      ${next && m ? '<span class="new-badge next">Next</span>' : fresh && m ? '<span class="new-badge">New</span>' : ''}
      ${done ? `<span class="done-badge" title="Done">${icon('check')}</span>` : ''}
      ${p && !done && p.progress > 0 ? `<div class="card-prog"><i style="width:${pct(p.progress)}"></i></div>` : ''}
    </div>
    <div class="body">
      <div class="name">${esc(m?.title || a.title)}</div>
      <div class="meta"><span class="dev">${m ? meta : 'Not available right now'}</span></div>
    </div>
  </button>`;
}

function studentHome() {
  const s = currentStudent();
  const list = assignmentsOf(s.id);
  const isDone = (a) => progressOf(s.id, a.id)?.status === 'completed';
  const grid = (xs, next) => `<div class="grid">${xs.map((a) => assignedCard(s.id, a, a === next)).join('')}</div>`;
  // A course stays under To do, whole and in order, until all of it is done.
  const { courses, loose } = groupByCourse(list);
  const courseDone = (g) => g.items.every(isDone);
  const courseBlock = (g) => {
    const n = g.items.filter(isDone).length;
    const next = g.items.find((a) => !isDone(a) && progressOf(s.id, a.id)?.status !== 'submitted' && catalogModule(a.id));
    return `<div class="stu-course">
      <div class="stu-course-head">${icon('layers')}<h3>${esc(g.title)}</h3>
        <span class="n">${n} of ${g.items.length} done</span>
        <div class="stu-course-bar"><i style="width:${pct(n / g.items.length)}"></i></div></div>
      ${grid(g.items, next)}</div>`;
  };
  const todoCourses = courses.filter((g) => !courseDone(g));
  const doneCourses = courses.filter(courseDone);
  const todoLoose = loose.filter((a) => !isDone(a));
  const doneLoose = loose.filter(isDone);
  const todoCount = todoLoose.length + todoCourses.reduce((t, g) => t + g.items.filter((a) => !isDone(a)).length, 0);
  const doneCount = doneLoose.length + doneCourses.reduce((t, g) => t + g.items.length, 0);
  const todo = todoCourses.length || todoLoose.length
    ? `${todoCourses.map(courseBlock).join('')}${todoLoose.length ? `${todoCourses.length ? '<div class="stu-course-head loose"><h3>Other modules</h3></div>' : ''}${grid(todoLoose)}` : ''}`
    : '';
  const done = `${doneCourses.map(courseBlock).join('')}${doneLoose.length ? grid(doneLoose) : ''}`;
  const body = !list.length
    ? `<div class="empty-card">
        <div class="empty-ic">${icon('book')}</div>
        <h3>No modules assigned yet</h3>
        <p>When a grown-up assigns you something to learn, it will show up here.</p>
      </div>`
    : `${todo || `<div class="empty-card"><div class="empty-ic">${icon('check')}</div><h3>All done!</h3><p>You've finished everything. Nice work!</p></div>`}
       ${doneCount ? `<div class="section-head stu-done-head"><h2>Done</h2><span class="link" style="cursor:default">${doneCount}</span></div>${done}` : ''}`;
  return `<div class="stu">
      <header class="stu-head">
        <div class="stu-who">${avatar(s, 'lg')}<div><div class="kicker">Signed in</div><h1>Hi, ${esc(displayName(s))}!</h1></div></div>
        <button class="btn ghost" data-action="sign-out">${icon('users')} Switch user</button>
      </header>
      <section class="section">
        <div class="section-head"><h2>To do</h2>${todoCount ? `<span class="link" style="cursor:default">${todoCount}</span>` : ''}</div>
        ${body}
      </section>
    </div>`;
}

// ---------------------------------------------------------------- admin: family page

export function familyPage() {
  const students = S.profiles?.students || [];
  const lock = S.profiles?.adminLockMinutes ?? 10;
  const choices = LOCK_CHOICES.includes(lock) ? LOCK_CHOICES : [...LOCK_CHOICES, lock].sort((a, b) => a - b);
  const row = (t, d, right = '') => `<div class="set-row"><div class="l"><div class="t">${t}</div>${d ? `<div class="d">${d}</div>` : ''}</div>${right}</div>`;

  const list = students.length
    ? students.map((s) => {
      const n = assignmentsOf(s.id).length;
      return `<div class="set-row stu-row">
        <a class="stu-link" href="#/student/${encodeURIComponent(s.id)}">${avatar(s)}
          <div class="l"><div class="t">${esc(s.alias)}</div><div class="d">${s.firstName ? `${esc(s.firstName)} · ` : ''}${n ? `${n} module${n === 1 ? '' : 's'}` : 'No modules'} · ${s.hasPin ? 'PIN set' : 'No PIN'}</div></div></a>
        <div class="row-acts">
          <button class="btn sm primary" data-action="assign-student" data-id="${esc(s.id)}">Assign</button>
          <button class="btn sm ghost" data-action="edit-student" data-id="${esc(s.id)}">Edit</button>
          <button class="btn sm ghost" data-action="set-pin" data-id="${esc(s.id)}">${s.hasPin ? 'Change PIN' : 'Set PIN'}</button>
          ${s.hasPin ? `<button class="btn sm ghost" data-action="clear-pin" data-id="${esc(s.id)}">Clear PIN</button>` : ''}
          <button class="btn sm icon subtle" data-action="remove-student" data-id="${esc(s.id)}" title="Remove">${icon('trash')}</button>
        </div>
      </div>`;
    }).join('')
    : `<div class="set-empty">No student profiles yet. Add one so they can sign in.</div>`;

  return `<div class="page settings">
    <div class="page-head"><div><h1>Family</h1></div>
      <button class="btn primary" data-action="add-student">${icon('plus')} Add student</button></div>

    <section class="set-group"><h2>Students</h2>${list}</section>

    <section class="set-group"><h2>Admin</h2>
      ${row('Admin password', 'Needed to manage students and catalogs. There is no online recovery: a forgotten password means resetting this computer\'s profiles.',
        '<button class="btn sm ghost" data-action="change-password">Change</button>')}
      ${row('Lock admin mode', 'Return to the start screen after this long without activity.',
        `<select class="select" data-change="lock-minutes">${choices.map((m) => `<option value="${m}"${m === lock ? ' selected' : ''}>${m} minutes</option>`).join('')}</select>`)}
      ${row('Lock now', 'Go back to the start screen.', `<button class="btn sm ghost" data-action="sign-out">${icon('lock')} Lock</button>`)}
    </section>
  </div>`;
}

// ---------------------------------------------------------------- admin: one student

function progressPill(p) {
  if (!p) return '<span class="pill prog-none">Not started</span>';
  if (p.status === 'completed') return `<span class="pill prog-done">${icon('check')} Completed ${esc(ago(p.completedAt).toLowerCase())}</span>`;
  if (p.status === 'submitted') return `<span class="pill prog-hand">${icon('clock')} Handed in</span>`;
  if (p.gradedAt) return `<span class="pill prog-going">Returned · ${pct(p.lastScore ?? 0)}</span>`;
  return `<span class="pill prog-going">In progress${p.progress > 0 ? ` · ${pct(p.progress)}` : ''}</span>`;
}

function assignmentRow(studentId, a) {
  const m = catalogModule(a.id);
  const p = progressOf(studentId, a.id);
  const why = unavailableReason(a);
  // Packaged modules: say so when it isn't on this computer yet.
  const pkg = packageState(m);
  const pkgNote = pkg && pkg.kind !== 'ok' && S.packages[a.id] ? `<br><span class="${pkg.kind === 'err' ? 'warn-text' : 'muted'}">${esc(pkg.kind === 'err' ? 'Download failed. See the module page.' : pkg.text.split('.')[0])}</span>` : '';
  const stats = p ? [p.bestScore != null && `best ${pct(p.bestScore)}${p.attempts > 1 ? ` in ${p.attempts} tries` : ''}`, duration(p.timeSpentSecs), `last opened ${ago(p.lastOpenedAt).toLowerCase()}`].filter(Boolean).map(esc).join(' · ') : '';
  const src = source(a.sourceId);
  const sub = [TYPES[a.type]?.label, m?.subject || a.subject, multi() && src?.name, `assigned ${ago(a.assignedAt).toLowerCase()}`].filter(Boolean).map(esc).join(' · ');
  const title = m ? `<a href="#/module/${encodeURIComponent(a.id)}">${esc(m.title)}</a>` : esc(a.title);
  return `<div class="set-row asg-row${m ? '' : ' off'}">
    ${typeIcon(m || a)}
    <div class="l"><div class="t">${title}</div><div class="d">${sub}${stats ? `<br>${stats}` : ''}${why ? `<br><span class="warn-text">${esc(why)}</span>` : ''}${pkgNote}</div></div>
    ${progressPill(p)}
    <div class="row-acts">${a.type === 'printable' && m ? `<button class="btn sm ${p?.status === 'submitted' ? 'primary' : 'ghost'}" data-action="grade" data-sid="${esc(studentId)}" data-mid="${esc(a.id)}">${p?.status === 'completed' ? 'Regrade' : 'Grade'}</button>` : ''}<button class="btn sm ghost" data-action="unassign" data-sid="${esc(studentId)}" data-mid="${esc(a.id)}">Unassign</button></div>
  </div>`;
}

/** A student's assignments: one group per course, then the rest. */
function assignmentGroups(studentId, list) {
  const { courses, loose } = groupByCourse(list);
  const done = (a) => progressOf(studentId, a.id)?.status === 'completed';
  const groups = courses.map((g) => {
    const c = catalogCourse(g.id);
    const title = c ? `<a href="#/course/${encodeURIComponent(g.id)}">${esc(g.title)}</a>` : esc(g.title);
    const partial = c && c.modules.length > g.items.length ? ` · ${g.items.length} of ${c.modules.length} modules assigned` : '';
    const following = isFollowing(studentId, g.id);
    const follow = following
      ? ` · following, new modules are added automatically</span><button class="btn sm ghost" data-action="unfollow-course" data-sid="${esc(studentId)}" data-cid="${esc(g.id)}">Stop following</button>`
      : '</span>';
    return `<section class="set-group"><h2${following ? ' class="has-act"' : ''}>${icon('layers')} ${title} <span class="h-sub">${g.items.filter(done).length} of ${g.items.length} done${partial}${follow}</h2>
      ${g.items.map((a) => assignmentRow(studentId, a)).join('')}</section>`;
  });
  if (loose.length) groups.push(`<section class="set-group"><h2>${courses.length ? 'Other modules' : 'Assigned modules'}</h2>${loose.map((a) => assignmentRow(studentId, a)).join('')}</section>`);
  return groups.join('');
}

export function studentPage(id) {
  const s = S.profiles?.students.find((x) => x.id === id);
  if (!s) {
    return `<div class="page"><div class="empty"><h3>Student not found</h3><p>This profile may have been removed.</p><a class="btn ghost" href="#/family">Back to Family</a></div></div>`;
  }
  const list = assignmentsOf(s.id);
  const completed = list.filter((a) => progressOf(s.id, a.id)?.status === 'completed').length;
  return `<div class="page settings">
    <div class="page-head">
      <div class="stu-who">${avatar(s, 'lg')}<div><div class="kicker"><a href="#/family">Family</a></div><h1>${esc(s.alias)}</h1>
        <div class="sub">${[s.firstName, list.length ? `${completed} of ${list.length} completed` : ''].filter(Boolean).map(esc).join(' · ')}</div></div></div>
      <div class="row-acts">
        <button class="btn ghost" data-action="edit-student" data-id="${esc(s.id)}">Edit</button>
        <button class="btn primary" data-action="assign-student" data-id="${esc(s.id)}">${icon('plus')} Assign modules</button>
      </div>
    </div>
    ${list.length ? assignmentGroups(s.id, list) : `<section class="set-group"><h2>Assigned modules</h2><div class="set-empty">No modules assigned yet. Use <b>Assign modules</b> to pick some from your catalogs.</div></section>`}
  </div>`;
}
