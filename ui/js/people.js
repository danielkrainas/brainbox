// Profiles & sign-in screens: first-run onboarding, the chooser, the student
// home, and the admin "Family" page. Pure render functions like views.js.

import { icon } from './icons.js';
import { S } from './store.js';
import { esc, hashHue, initials } from './util.js';

export const LOCK_CHOICES = [5, 10, 15, 30, 60];

export const displayName = (s) => s?.firstName || s?.alias || 'Student';

export function avatar(s, cls = '') {
  return `<div class="avatar ${cls}" style="--h:${hashHue(s?.id || s?.alias || '')}" aria-hidden="true">${esc(initials(s?.alias))}</div>`;
}

/** Which full-window screen to show instead of the admin shell, if any. */
export function screenMode() {
  if (!S.profiles) return 'loading';
  if (!S.profiles.setupComplete) return 'onboarding';
  if (S.session.kind === 'student' && currentStudent()) return 'student';
  if (S.session.kind === 'admin') return null;
  return 'chooser';
}

export const currentStudent = () => S.profiles?.students.find((s) => s.id === S.session.id) || null;

export function screen(mode) {
  switch (mode) {
    case 'onboarding': return onboarding();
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
      <div class="ob-acts"><span></span><button class="btn primary lg" data-action="ob-next">Get started</button></div>`;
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

function studentHome() {
  const s = currentStudent();
  return `<div class="stu">
      <header class="stu-head">
        <div class="stu-who">${avatar(s, 'lg')}<div><div class="kicker">Signed in</div><h1>Hi, ${esc(displayName(s))}!</h1></div></div>
        <button class="btn ghost" data-action="sign-out">${icon('users')} Switch user</button>
      </header>
      <section class="section">
        <div class="section-head"><h2>Your modules</h2></div>
        <div class="empty-card">
          <div class="empty-ic">${icon('book')}</div>
          <h3>No modules assigned yet</h3>
          <p>When a grown-up assigns you something to learn, it will show up here.</p>
        </div>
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
    ? students.map((s) => `<div class="set-row stu-row">
        ${avatar(s)}
        <div class="l"><div class="t">${esc(s.alias)}</div><div class="d">${s.firstName ? `${esc(s.firstName)} · ` : ''}${s.hasPin ? 'PIN set' : 'No PIN'}</div></div>
        <div class="row-acts">
          <button class="btn sm ghost" data-action="edit-student" data-id="${esc(s.id)}">Edit</button>
          <button class="btn sm ghost" data-action="set-pin" data-id="${esc(s.id)}">${s.hasPin ? 'Change PIN' : 'Set PIN'}</button>
          ${s.hasPin ? `<button class="btn sm ghost" data-action="clear-pin" data-id="${esc(s.id)}">Clear PIN</button>` : ''}
          <button class="btn sm icon subtle" data-action="remove-student" data-id="${esc(s.id)}" title="Remove">${icon('trash')}</button>
        </div>
      </div>`).join('')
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
