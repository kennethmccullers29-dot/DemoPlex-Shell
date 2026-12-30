// Lets a page blend into our window: the scrollbar of 2002, no white behind the page, and soft edges.
// The colors of the frame of the file window, from the top of the page to its end.
const PAPER = 'linear-gradient(#fefeff 6px, #cbd6e8 calc(100% - 32px), #c7d3e5)';
if (window === window.top) {
  bars();
  blend();
}

// A sheet that is made here also works on sites that forbid styles from elsewhere.
function style(text) {
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(text);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
}

function bars() {
  const arrow = d => `url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='16' height='14'%3E%3Cpath d='${d}' fill='%23e8f2ff' stroke='%236f9fdc'/%3E%3C/svg%3E")`;
  // The last arrow leaves room for the dots in the corner of the window.
  style(`
    /* Where a page sets these, the rules below don't count. */
    :root, body { scrollbar-color: auto !important; scrollbar-width: auto !important; }
    ::-webkit-scrollbar { width: 18px; height: 18px; background: transparent; }
    ::-webkit-scrollbar-track, ::-webkit-scrollbar-corner { background: transparent; }
    /* The bar of the page itself is that of its body. */
    body::-webkit-scrollbar:vertical, :root::-webkit-scrollbar:vertical { background: ${PAPER}; }
    body::-webkit-scrollbar:horizontal, :root::-webkit-scrollbar:horizontal, body::-webkit-scrollbar-corner { background: #c7d3e5; }
    ::-webkit-scrollbar-thumb { border: 1px solid #86aee4; border-radius: 4px; background: linear-gradient(90deg, #fff, #d3e4fa 45%, #a9c9f3); }
    ::-webkit-scrollbar-thumb:horizontal { background: linear-gradient(#fff, #d3e4fa 45%, #a9c9f3); }
    ::-webkit-scrollbar-thumb:hover { border-color: #5d9eeb; }
    ::-webkit-scrollbar-button:single-button { width: 18px; height: 16px; background: no-repeat center; }
    ::-webkit-scrollbar-button:single-button:vertical:decrement { background-image: ${arrow("M8 3.5 14.5 10.5H1.5Z")}; }
    ::-webkit-scrollbar-button:single-button:vertical:increment { background-image: ${arrow("M8 10.5 14.5 3.5H1.5Z")}; }
    body::-webkit-scrollbar-button:single-button:vertical:increment { height: 50px; background-position: center top 2px; }
  `);
}

function blend() {
  // White is taken from the page and from what goes all across or down it, such as its head, foot and sides. Smaller white parts are meant to be white.
  // They get the paper and don't become clear, for a head that stays in place must still hide what scrolls under it.
  // In what stays in place the paper is laid by hand, for there it can't follow the window by itself.
  const paper = (e, stays) => e.style.setProperty('background', stays ? `${PAPER} 0 ${-e.getBoundingClientRect().top}px / 100% 100vh no-repeat` : PAPER + ' fixed', 'important');
  const look = e => {
    const s = getComputedStyle(e), [r, g, b, a = 1] = (s.backgroundColor.match(/[\d.]+/g) || []).map(Number);
    return { none: a === 0, white: a > 0 && Math.min(r, g, b) >= 240 && s.backgroundImage === 'none', moves: s.transform !== 'none', stays: s.position === 'fixed' };
  };
  const under = (e, deep, stays) => {
    // shortcut: only the first 300 parts of each part, raise it if white bands stay on long pages.
    for (const c of [...e.children].slice(0, 300)) {
      const across = c.offsetWidth >= innerWidth * .85, down = c.offsetHeight >= innerHeight * .9;
      // What has no size can still hold parts that have one, for they are placed freely.
      const empty = !c.offsetHeight || !c.offsetWidth;
      if (!(across || down || empty && c.children.length) || /^(INPUT|TEXTAREA|BUTTON|IFRAME|VIDEO|CANVAS)$/.test(c.tagName)) continue;
      const l = look(c);
      const s = stays || l.stays;
      // The paper would move along with the others.
      if (l.moves && !s) continue;
      if (l.white) paper(c, s);
      if (deep) under(c, deep - 1, s);
    }
  };
  const edge = document.createElement('div');
  let light;
  const work = () => {
    // There is none yet when this script starts.
    const html = document.documentElement;
    if (!document.body) return;
    if (!edge.isConnected) html.append(edge);
    if (!light) {
      const [h, b] = [html, document.body].map(look);
      light = getComputedStyle(html).colorScheme !== 'dark' && [h, b].every(l => l.white || l.none);
      if (!light) return;
      paper(html);
      if (b.white) document.body.style.setProperty('background-color', 'transparent', 'important');
    }
    under(document.body, 9);
  };
  // The edges fade into the window.
  edge.setAttribute('aria-hidden', 'true');
  edge.dataset.longdays = '';
  const soft = (to, n) => `linear-gradient(to ${to}, #000, #000b ${n * .25}px, #0005 ${n * .55}px, transparent ${n}px)`;
  edge.style.cssText = `all: initial; position: fixed; inset: 0; z-index: 2147483647; pointer-events: none; background: ${PAPER};
    mask: ${soft('bottom', 14)}, ${soft('top', 30)}, ${soft('right', 14)}, ${soft('left', 14)};`;
  style('@media print { :root { background: none !important; } [data-longdays] { display: none !important; } }');
  let waits = 0;
  const soon = () => waits ||= setTimeout(() => { waits = 0; work(); }, 400);
  document.addEventListener('DOMContentLoaded', () => {
    work();
    // Many pages build themselves only later.
    new MutationObserver(soon).observe(document.body, { childList: true, subtree: true });
  });
  addEventListener('load', work);
}
