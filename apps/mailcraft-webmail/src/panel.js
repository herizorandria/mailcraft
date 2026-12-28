// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
// The assistant beside the browser app, not in a tab of its own: the app asks for the window
// "mailcraft-assistant", and gets a frame at the right of its canvas, which makes room for it.
(() => {
  const NAME = 'mailcraft-assistant', KEPT = 'mailcraft-assistant-width', root = document.documentElement;
  const french = root.lang === 'fr', open = window.open.bind(window);
  let panel, frame;
  const wide = (w) => Math.round(Math.min(Math.max(w, 340), Math.max(340, innerWidth * 0.6)));
  const size = (w) => root.style.setProperty('--assistant', `${wide(w)}px`);
  const kept = () => { try { return Number(localStorage.getItem(KEPT)) || 420; } catch { return 420; } };
  const make = (tag, set, into) => into.appendChild(Object.assign(document.createElement(tag), set));
  const close = () => {
    root.classList.remove('with-assistant');
    document.getElementById('mailcraft_canvas')?.focus();
  };
  const build = () => {
    panel = make('aside', { id: 'assistant_panel', ariaLabel: 'Assistant' }, document.body);
    const edge = make('div', { id: 'assistant_edge' }, panel);
    const shut = french ? 'Fermer' : 'Close';
    make('button', { type: 'button', textContent: '×', title: shut, ariaLabel: shut, onclick: close }, panel);
    frame = make('iframe', { name: NAME, title: 'Assistant', allow: 'microphone' }, panel);
    edge.onpointerdown = (e) => { edge.setPointerCapture(e.pointerId); root.classList.add('sizing'); };
    edge.onpointermove = (e) => { if (edge.hasPointerCapture(e.pointerId)) size(innerWidth - e.clientX); };
    edge.onlostpointercapture = () => {
      root.classList.remove('sizing');
      try { localStorage.setItem(KEPT, String(panel.offsetWidth)); } catch { /* Not kept, then. */ }
    };
    addEventListener('resize', () => size(kept()));
  };
  window.open = (url, name, ...rest) => {
    if (name !== NAME) return open(url, name, ...rest);
    if (!panel) build();
    size(kept());
    root.classList.add('with-assistant');
    frame.src = new URL(url, document.baseURI).href;
    frame.focus();
    return frame.contentWindow;
  };
})();
