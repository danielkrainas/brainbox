// The module player: a full-window screen that shows one module, for a
// student working on it or an admin previewing it.
//
// The markup is rendered once per module (render() leaves identical HTML
// alone, so a video keeps playing through background re-renders); anything
// that changes while it's open is done here, on the live DOM, by mount().

import { icon } from './icons.js';
import { S, progressOf, printableState } from './store.js';
import { esc, bytes } from './util.js';
import { typeChip } from './modules.js';

const T = window.__TAURI__;

export function playerScreen() {
  const p = S.player;
  if (!p.content) {
    // A packaged module downloading for the first time: { done, total }.
    const d = p.download;
    const pct = d?.total ? Math.min(100, Math.round((d.done / d.total) * 100)) : null;
    const dl = d ? `<div class="pl-download"><div class="t">Getting this module ready…</div>
      ${pct !== null ? `<div class="bar"><i style="width:${pct}%"></i></div>` : ''}
      <div class="s">${bytes(d.done)}${d.total ? ` of ${bytes(d.total)}` : ''}</div></div>` : '';
    return `<div class="player"><header class="pl-bar">${backButton()}</header><div class="scr-center">${dl || '<span class="spinner"></span>'}</div></div>`;
  }
  const m = p.content.module;
  return `<div class="player player-${esc(m.type)}" tabindex="-1">
    <header class="pl-bar">
      ${backButton()}
      <div class="pl-title">${typeChip(m)}<h1>${esc(m.title)}</h1></div>
      <div class="pl-right"><div class="pl-progress" data-pl-progress hidden><i></i></div><span class="pl-status" data-pl-status></span>
        ${!p.preview && m.completion?.mode === 'manual' ? `<button class="btn primary" data-action="mark-done" data-pl-done hidden>${icon('check')} I'm done</button>` : ''}
        ${p.preview ? '<span class="chip">Preview</span>' : ''}</div>
    </header>
    <div class="pl-body">${body(p.content)}</div>
  </div>`;
}

function backButton() {
  return `<button class="btn ghost" data-action="close-player">${icon('back')} ${S.player?.preview ? 'Close preview' : 'Back'}</button>`;
}

function body(c) {
  const m = c.module;
  switch (m.type) {
    case 'article':
      // Sanitised by the backend (content::prepare_article).
      return `<article class="pl-article selectable">${c.html || ''}</article><div class="pl-end" data-pl-end></div>`;
    case 'video':
      return `<div class="pl-video"><video controls preload="metadata" src="${esc(c.src)}"></video></div>`;
    case 'quiz':
      return `<div class="pl-quiz" data-quiz></div>`;
    case 'html':
      // No allow-same-origin: the module gets an opaque origin, so it can't
      // touch Brainbox, its storage or its IPC. It talks to us only through
      // postMessage (see onModuleMessage).
      return `<div class="pl-frame-wrap"><iframe class="pl-frame" sandbox="allow-scripts" referrerpolicy="no-referrer" src="${esc(c.src)}" title="${esc(m.title)}"></iframe></div>`;
    case 'external':
      return `<div class="scr-center"><div class="pl-card">
          <div class="empty-ic">${icon('external')}</div>
          <h2>This one opens in your web browser</h2>
          ${m.description ? `<p>${esc(m.description)}</p>` : ''}
          <button class="btn primary lg" data-action="open-url" data-url="${esc(c.src)}">${icon('external')} Open in browser</button>
        </div></div>`;
    case 'printable': {
      const isImage = /\.(png|jpe?g|gif|webp)$/i.test(m.entry || '');
      const graded = m.completion?.mode === 'graded';
      const preview = S.player?.preview;
      return `<div class="pl-printable"><div class="pl-card">
          <div class="empty-ic">${icon('printer')}</div>
          <h2>Print this one out</h2>
          ${m.description ? `<p>${esc(m.description)}</p>` : ''}
          <ol class="pr-steps">
            <li><b>Print it.</b> It opens in your computer's viewer: print from there.</li>
            <li><b>Do it on paper.</b></li>
            <li>${graded ? '<b>Give it to a grown-up</b> to check, then press <b>I’ve handed it in</b>.' : '<b>Press I’m done</b> when you’ve finished.'}</li>
          </ol>
          <div class="pr-acts">
            <button class="btn primary lg" data-action="open-printable" data-id="${esc(m.id)}">${icon('printer')} Print it</button>
            ${preview && m.hasAnswerKey ? `<button class="btn ghost lg" data-action="open-printable" data-id="${esc(m.id)}" data-key="1">${icon('check')} Answer key</button>` : ''}
            ${!preview && graded ? `<button class="btn ghost lg" data-action="hand-in" data-pr-handin hidden>${icon('upload')} I’ve handed it in</button>` : ''}
          </div>
          <div class="pr-state" data-pr-state hidden></div>
        </div>
        ${isImage ? `<img class="pr-preview" src="${esc(c.src)}" alt="${esc(m.title)}">` : ''}
      </div>`;
    }
    default:
      return `<div class="scr-center"><div class="pl-card"><div class="empty-ic">${icon('sparkle')}</div>
        <h2>Coming soon</h2><p>Brainbox can't run this kind of module yet.</p></div></div>`;
  }
}

// ---------------------------------------------------------------- reporting

/** The open module, for reporting: { id, openedAt, lastTime, finished, lastProgress }. */
let session = null;

/** Tell the backend what happened (students only; previews aren't recorded). */
export function report(kind, extra = {}) {
  if (!session || S.player?.preview || S.player?.id !== session.id) return Promise.resolve();
  return T.core.invoke('record_progress', { id: session.id, report: { kind, ...extra } }).catch((e) => {
    T.core.invoke('log_ui', { level: 'warn', message: `record_progress ${kind} failed: ${e}` }).catch(() => {});
  });
}

function finished(extra = {}) {
  if (session?.finished) return;
  if (session && extra.score == null) session.finished = true;
  report('finished', extra);
}

function reportProgress(value) {
  if (!session || value < session.lastProgress + 0.05) return;
  session.lastProgress = value;
  report('progress', { value });
}

/** Call before the player closes: records the time spent. */
export function close() {
  if (!session) return;
  const secs = Math.round((Date.now() - session.lastTime) / 1000);
  if (secs > 0) report('time', { secs });
  session = null;
}

/** Show the stored progress in the player bar (after any progress change). */
export function refreshStatus() {
  const root = document.querySelector('.player');
  if (!root || !S.player || S.player.preview || S.session.kind !== 'student') return;
  const p = progressOf(S.session.id, S.player.id);
  const status = root.querySelector('[data-pl-status]');
  const done = root.querySelector('[data-pl-done]');
  if (done) done.hidden = p?.status === 'completed';
  refreshPrintable(root, p);
  if (!status) return;
  if (p?.status === 'completed') {
    const score = p.bestScore != null ? ` · best ${Math.round(p.bestScore * 100)}%` : '';
    status.innerHTML = `${icon('check')} Completed${score}`;
    status.classList.add('done');
  } else if (p?.attempts) {
    status.textContent = `Best so far: ${Math.round((p.bestScore || 0) * 100)}%`;
  }
}

/** Printables: what's happened to the student's sheet (live, since the
 *  player's HTML must not change while it's open). */
function refreshPrintable(root, p) {
  const el = root.querySelector('[data-pr-state]');
  const btn = root.querySelector('[data-pr-handin]');
  if (!el) return;
  const st = printableState(p);
  const score = (v) => (v != null ? ` · ${Math.round(v * 100)}%` : '');
  const note = p?.gradeNote ? `<div class="pr-note">“${esc(p.gradeNote)}”</div>` : '';
  const text = {
    todo: '',
    handedIn: `${icon('clock')}<div><b>Handed in.</b> A grown-up will check it soon.</div>`,
    returned: `${icon('refresh')}<div><b>Checked${score(p?.lastScore)}.</b> Have another go, then hand it in again.${note}</div>`,
    done: `${icon('check')}<div><b>Checked${score(p?.bestScore)}. Well done!</b>${note}</div>`,
  }[st];
  el.hidden = !text;
  el.className = `pr-state ${st}`;
  el.innerHTML = text;
  if (btn) btn.hidden = st === 'handedIn' || st === 'done';
}

// ---------------------------------------------------------------- quiz

let quiz = null; // { id, view, order, i, responses, result, pass, el }

function shuffled(n) {
  const a = [...Array(n).keys()];
  for (let i = n - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [a[i], a[j]] = [a[j], a[i]];
  }
  return a;
}

function startQuiz(el, content) {
  const v = content.quiz;
  quiz = {
    id: content.module.id,
    view: v,
    order: v.shuffle ? shuffled(v.questions.length) : [...v.questions.keys()],
    i: 0,
    responses: {},
    result: null,
    busy: false,
    pass: content.module.completion?.pass ?? null,
    el,
  };
  el.onclick = onQuizClick;
  el.oninput = (e) => {
    if (e.target.matches('[data-qz-text]')) {
      quiz.responses[current().id] = e.target.value;
      quiz.el.querySelector('[data-qz="next"]').disabled = !answered(current());
    }
  };
  el.onkeydown = (e) => {
    if (e.key === 'Enter' && e.target.matches('[data-qz-text]') && answered(current())) next();
  };
  drawQuiz();
}

const current = () => quiz.view.questions[quiz.order[quiz.i]];

function answered(q) {
  const r = quiz.responses[q.id];
  if (q.type === 'multiple') return Array.isArray(r) && r.length > 0;
  if (q.type === 'text') return typeof r === 'string' && r.trim() !== '';
  return r != null;
}

function drawQuiz() {
  if (quiz.result) return drawResult();
  const q = current();
  const n = quiz.view.questions.length;
  const last = quiz.i === n - 1;
  const r = quiz.responses[q.id];
  const picked = (i) => (q.type === 'multiple' ? (r || []).includes(i) : r === i);
  const input = q.type === 'text'
    ? `<input class="input qz-text" data-qz-text type="text" value="${esc(r || '')}" placeholder="Type your answer" autocomplete="off" spellcheck="false">`
    : `<div class="qz-choices" role="${q.type === 'multiple' ? 'group' : 'radiogroup'}">${q.choices.map((c, i) => `
        <button class="qz-choice${picked(i) ? ' on' : ''} ${q.type}" data-qz-choice="${i}" role="${q.type === 'multiple' ? 'checkbox' : 'radio'}" aria-checked="${picked(i)}">
          <span class="qz-key">${i < 9 ? i + 1 : ''}</span><span class="qz-mark"></span><span class="qz-label">${esc(c)}</span></button>`).join('')}</div>`;
  quiz.el.innerHTML = `<div class="qz">
    <div class="qz-top"><span>Question ${quiz.i + 1} of ${n}</span>
      <div class="qz-dots">${quiz.order.map((_, k) => `<i class="${k === quiz.i ? 'on' : answered(quiz.view.questions[quiz.order[k]]) ? 'done' : ''}"></i>`).join('')}</div></div>
    <h2 class="qz-prompt selectable">${esc(q.prompt)}</h2>
    ${q.type === 'multiple' ? '<p class="qz-hint">Pick all that apply.</p>' : ''}
    ${input}
    <div class="qz-acts">
      ${quiz.i > 0 ? `<button class="btn ghost lg" data-qz="back">${icon('back')} Back</button>` : '<span></span>'}
      <button class="btn primary lg" data-qz="next"${answered(q) && !quiz.busy ? '' : ' disabled'}>${quiz.busy ? '<span class="spinner"></span> Checking…' : last ? 'Finish' : `Next ${icon('forward')}`}</button>
    </div>
  </div>`;
  quiz.el.querySelector('[data-qz-text]')?.focus();
}

function pick(i) {
  const q = current();
  if (q.type === 'text' || i >= q.choices.length) return;
  if (q.type === 'multiple') {
    const set = new Set(quiz.responses[q.id] || []);
    set.has(i) ? set.delete(i) : set.add(i);
    quiz.responses[q.id] = [...set].sort((a, b) => a - b);
  } else {
    quiz.responses[q.id] = i;
  }
  drawQuiz();
}

async function next() {
  if (!answered(current()) || quiz.busy) return;
  if (quiz.i < quiz.view.questions.length - 1) {
    quiz.i++;
    return drawQuiz();
  }
  quiz.busy = true;
  drawQuiz();
  const q = quiz;
  try {
    q.result = await T.core.invoke('submit_quiz', { id: q.id, responses: q.responses });
  } catch (e) {
    q.busy = false;
    if (quiz === q) drawQuiz();
    T.core.invoke('log_ui', { level: 'warn', message: `submit_quiz failed: ${e}` }).catch(() => {});
    return;
  }
  q.busy = false;
  if (quiz === q) drawQuiz();
}

function onQuizClick(e) {
  const c = e.target.closest('[data-qz-choice]');
  if (c) return pick(Number(c.dataset.qzChoice));
  const a = e.target.closest('[data-qz]')?.dataset.qz;
  if (a === 'back' && quiz.i > 0) { quiz.i--; drawQuiz(); }
  if (a === 'next') next();
  if (a === 'retry') {
    Object.assign(quiz, { i: 0, responses: {}, result: null, order: quiz.view.shuffle ? shuffled(quiz.view.questions.length) : quiz.order });
    drawQuiz();
  }
}

function answerText(q, ans) {
  if (q.type === 'text') return (Array.isArray(ans) ? ans : [ans]).filter(Boolean).join(' or ');
  return (Array.isArray(ans) ? ans : [ans]).map((i) => q.choices[i]).filter((x) => x != null).join(', ');
}

function drawResult() {
  const r = quiz.result;
  const pct = Math.round(r.score * 100);
  const passed = quiz.pass == null || r.score >= quiz.pass;
  const byId = Object.fromEntries(r.questions.map((x) => [x.id, x]));
  const review = quiz.order.map((k) => {
    const q = quiz.view.questions[k];
    const res = byId[q.id];
    return `<li class="${res.correct ? 'ok' : 'miss'}">
      <div class="qr-head"><span class="qr-ic">${icon(res.correct ? 'check' : 'x')}</span><span class="selectable">${esc(q.prompt)}</span></div>
      <div class="qr-body">
        <div>Your answer: <b>${esc(answerText(q, quiz.responses[q.id]) || '—')}</b></div>
        ${res.correct ? '' : `<div>Right answer: <b>${esc(answerText(q, res.answer))}</b></div>`}
        ${res.explain ? `<div class="qr-explain">${esc(res.explain)}</div>` : ''}
      </div></li>`;
  }).join('');
  quiz.el.innerHTML = `<div class="qz qz-result">
    <div class="qz-score ${passed ? 'pass' : 'try'}"><div class="big">${pct}%</div>
      <div><h2>${passed ? (pct === 100 ? 'Perfect score!' : 'Great job!') : 'Good try!'}</h2>
      <p>You got ${r.correct} of ${r.total} right.${passed ? '' : quiz.pass != null ? ` You need ${Math.round(quiz.pass * 100)}% to finish this one. Have another go!` : ''}</p></div></div>
    <ol class="qz-review">${review}</ol>
    <div class="qz-acts"><button class="btn ghost lg" data-qz="retry">${icon('refresh')} Try again</button>
      <button class="btn primary lg" data-action="close-player">Done</button></div>
  </div>`;
}

/** Number keys pick choices while a quiz question is showing. */
document.addEventListener('keydown', (e) => {
  if (!quiz || quiz.result || !document.body.contains(quiz.el) || e.target.matches?.('input, textarea')) return;
  if (/^[1-9]$/.test(e.key)) pick(Number(e.key) - 1);
  // (A focused button handles Enter itself, as a click.)
  if (e.key === 'Enter' && !e.target.closest?.('button') && answered(current())) next();
});

// ---------------------------------------------------------------- HTML modules

let onMessage = null;

/** Messages from a sandboxed module: { brainbox: 1, type, ... }. */
function onModuleMessage(root, d) {
  const bar = root.querySelector('[data-pl-progress]');
  const status = root.querySelector('[data-pl-status]');
  if (d.type === 'progress' && typeof d.value === 'number') {
    const v = Math.max(0, Math.min(1, d.value));
    bar.hidden = false;
    bar.querySelector('i').style.width = `${v * 100}%`;
    reportProgress(v);
  }
  if (d.type === 'complete') {
    bar.hidden = false;
    bar.querySelector('i').style.width = '100%';
    const score = typeof d.score === 'number' && isFinite(d.score) ? Math.max(0, Math.min(1, d.score)) : null;
    status.innerHTML = `${icon('check')} Finished${score != null ? ` · ${Math.round(score * 100)}%` : ''}`;
    status.classList.add('done');
    finished(score != null ? { score } : {});
  }
}

/** Wire up a freshly rendered player. */
export function mount(root) {
  // Take focus so Escape/space work straight away (the button that opened
  // the player is gone from the page).
  root.querySelector('.player')?.focus({ preventScroll: true });

  close();
  if (S.player?.content && !S.player.preview) {
    session = { id: S.player.id, openedAt: Date.now(), lastTime: Date.now(), finished: false, lastProgress: 0 };
    report('opened');
    refreshStatus();
  }

  // Articles finish when the end has been on screen (after a few seconds,
  // so opening a short article isn't "reading" it).
  const end = root.querySelector('[data-pl-end]');
  if (end && session) {
    const s = session;
    const io = new IntersectionObserver((entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      io.disconnect();
      setTimeout(() => { if (session === s) finished(); }, Math.max(0, 5000 - (Date.now() - s.openedAt)));
    });
    io.observe(end);
  }

  quiz = null;
  const qel = root.querySelector('[data-quiz]');
  if (qel && S.player?.content?.quiz) startQuiz(qel, S.player.content);

  if (onMessage) window.removeEventListener('message', onMessage);
  onMessage = null;
  const frame = root.querySelector('.pl-frame');
  if (frame) {
    onMessage = (e) => {
      // Only our module's frame, only our message shape.
      if (e.source !== frame.contentWindow || e.data?.brainbox !== 1 || typeof e.data.type !== 'string') return;
      onModuleMessage(root, e.data);
    };
    window.addEventListener('message', onMessage);
  }
  const video = root.querySelector('.pl-video video');
  if (video) {
    video.addEventListener('timeupdate', () => { if (video.duration) reportProgress(video.currentTime / video.duration); });
    video.addEventListener('ended', () => finished());
    video.addEventListener('error', () => {
      const code = video.error?.code;
      T.core.invoke('log_ui', { level: 'warn', message: `video failed (code ${code}): ${video.currentSrc}` }).catch(() => {});
      video.parentElement.innerHTML = `<div class="pl-card"><div class="empty-ic">${icon('alert')}</div><h2>This video can't play here</h2>
        <p>${code === 4 ? "This computer can't play this kind of video, or the file couldn't be loaded." : 'Something went wrong while loading the video.'}
        Ask a grown-up for help.</p></div>`;
    });
  }

  const article = root.querySelector('.pl-article');
  if (article) {
    // Links in articles open in the browser (web) or scroll (in-page).
    article.addEventListener('click', (e) => {
      const a = e.target.closest('a[href]');
      if (!a) return;
      e.preventDefault();
      const href = a.getAttribute('href');
      if (/^(https?:|mailto:)/i.test(href)) T.core.invoke('open_url', { url: href }).catch(() => {});
      else if (href.startsWith('#')) article.querySelector(`[id="${CSS.escape(href.slice(1))}"]`)?.scrollIntoView({ behavior: 'smooth' });
    });
  }
}
