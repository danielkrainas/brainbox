// The module player: a full-window screen that shows one module, for a
// student working on it or an admin previewing it.
//
// The markup is rendered once per module (render() leaves identical HTML
// alone, so a video keeps playing through background re-renders); anything
// that changes while it's open is done here, on the live DOM, by mount().

import { icon } from './icons.js';
import { S } from './store.js';
import { esc } from './util.js';
import { typeChip } from './modules.js';

const T = window.__TAURI__;

export function playerScreen() {
  const p = S.player;
  if (!p.content) {
    return `<div class="player"><header class="pl-bar">${backButton()}</header><div class="scr-center"><span class="spinner"></span></div></div>`;
  }
  const m = p.content.module;
  return `<div class="player player-${esc(m.type)}" tabindex="-1">
    <header class="pl-bar">
      ${backButton()}
      <div class="pl-title">${typeChip(m)}<h1>${esc(m.title)}</h1></div>
      <div class="pl-right">${p.preview ? '<span class="chip">Preview</span>' : ''}</div>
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
    case 'external':
      return `<div class="scr-center"><div class="pl-card">
          <div class="empty-ic">${icon('external')}</div>
          <h2>This one opens in your web browser</h2>
          ${m.description ? `<p>${esc(m.description)}</p>` : ''}
          <button class="btn primary lg" data-action="open-url" data-url="${esc(c.src)}">${icon('external')} Open in browser</button>
        </div></div>`;
    default:
      return `<div class="scr-center"><div class="pl-card"><div class="empty-ic">${icon('sparkle')}</div>
        <h2>Coming soon</h2><p>Brainbox can't run this kind of module yet.</p></div></div>`;
  }
}

/** Wire up a freshly rendered player. */
export function mount(root) {
  // Take focus so Escape/space work straight away (the button that opened
  // the player is gone from the page).
  root.querySelector('.player')?.focus({ preventScroll: true });
  const video = root.querySelector('.pl-video video');
  if (video) {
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
