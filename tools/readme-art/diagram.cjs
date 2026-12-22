// Draws Bolt's architecture diagram in the Excalidraw style.
// Writes architecture.svg (shown in the README) and architecture.excalidraw
// (the editable source: open it at excalidraw.com or in the Excalidraw app).
// Usage: node diagram.cjs ../../docs/assets
const fs = require('fs');
const path = require('path');
const rough = require('roughjs/bundled/rough.cjs.js');

const outDir = process.argv[2] || '.';
const gen = rough.generator();
const FONT = fs.readFileSync(path.join(__dirname, 'fonts/Excalifont-Regular.woff2')).toString('base64');

const W = 1060, H = 1200;
const INK = '#1e1e1e', MUTED = '#868e96';
const C = {
  yellow: ['#f08c00', '#fff3bf'],
  blue: ['#1971c2', '#d0ebff'],
  red: ['#e03131', '#ffe3e3'],
  gray: ['#868e96', '#f1f3f5'],
  green: ['#2f9e44', '#d3f9d8'],
  violet: ['#6741d9', '#e5dbff'],
  cyan: ['#0c8599', '#c5f6fa'],
};

let seed = 1000;
let nextId = 1;
const svg = [];
const elements = [];

function base(type, x, y, w, h, extra = {}) {
  const s = seed++;
  return {
    id: `bolt-${nextId++}`, type, x, y, width: w, height: h, angle: 0,
    strokeColor: INK, backgroundColor: 'transparent', fillStyle: 'solid',
    strokeWidth: 2, strokeStyle: 'solid', roughness: 1, opacity: 100,
    groupIds: [], frameId: null, roundness: null, seed: s,
    version: 1, versionNonce: s * 7, isDeleted: false, boundElements: null,
    updated: 1, link: null, locked: false, ...extra,
  };
}
function emit(drawable, extra = '') {
  for (const p of gen.toPaths(drawable)) {
    svg.push(`<path d="${p.d}" stroke="${p.stroke}" stroke-width="${p.strokeWidth}" fill="${p.fill || 'none'}" stroke-linecap="round" stroke-linejoin="round"${extra}/>`);
  }
}
const ro = (el, o = {}) => ({ seed: el.seed, roughness: 1, bowing: 1, strokeWidth: 2, stroke: el.strokeColor, ...o });
const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

function text(cx, y, s, size = 17, color = INK, align = 'center') {
  const w = Math.round(s.length * size * 0.52), h = Math.round(size * 1.25);
  const x = align === 'center' ? cx - w / 2 : cx;
  elements.push(base('text', x, y - size, w, h, {
    strokeColor: color, text: s, originalText: s, fontSize: size, fontFamily: 5,
    textAlign: align, verticalAlign: 'top', containerId: null, lineHeight: 1.25, autoResize: true,
  }));
  const anchor = align === 'center' ? 'middle' : 'start';
  svg.push(`<text x="${cx}" y="${y}" font-family="Excalifont" font-size="${size}" text-anchor="${anchor}" fill="${color}">${esc(s)}</text>`);
}

function roundRect(x, y, w, h, r) {
  return `M ${x + r} ${y} L ${x + w - r} ${y} Q ${x + w} ${y}, ${x + w} ${y + r} L ${x + w} ${y + h - r} Q ${x + w} ${y + h}, ${x + w - r} ${y + h} L ${x + r} ${y + h} Q ${x} ${y + h}, ${x} ${y + h - r} L ${x} ${y + r} Q ${x} ${y}, ${x + r} ${y}`;
}

function box(x, y, w, h, color, title, lines = []) {
  const [stroke, fill] = C[color];
  const el = base('rectangle', x, y, w, h, { strokeColor: stroke, backgroundColor: fill, roundness: { type: 3 } });
  elements.push(el);
  emit(gen.path(roundRect(x, y, w, h, 16), ro(el, { fill, fillStyle: 'solid' })));
  const titleSize = lines.length ? 23 : 17;
  const block = titleSize + lines.length * 24;
  const top = y + (h - block) / 2 + titleSize - 2;
  if (title) text(x + w / 2, top, title, titleSize);
  lines.forEach((l, i) => text(x + w / 2, top + 26 + i * 23, l, 16.5, '#495057'));
}

function head(x1, y1, x2, y2, el) {
  const a = Math.atan2(y2 - y1, x2 - x1), L = 16;
  for (const s of [-0.42, 0.42]) {
    emit(gen.line(x2, y2, x2 - L * Math.cos(a + s), y2 - L * Math.sin(a + s), ro(el, { roughness: 0.5 })));
  }
}
function arrow(points, color = INK) {
  const [x0, y0] = points[0];
  const xs = points.map((p) => p[0]), ys = points.map((p) => p[1]);
  const el = base('arrow', x0, y0, Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys), {
    strokeColor: color, points: points.map(([x, y]) => [x - x0, y - y0]),
    roundness: points.length > 2 ? { type: 2 } : null, lastCommittedPoint: null,
    startBinding: null, endBinding: null, startArrowhead: null, endArrowhead: 'arrow', elbowed: false,
  });
  elements.push(el);
  emit(points.length > 2 ? gen.curve(points, ro(el)) : gen.line(...points[0], ...points[1], ro(el)));
  const n = points.length;
  head(...points[n - 2], ...points[n - 1], el);
}

// Title
text(W / 2, 58, 'How Bolt rewrites a prompt', 36);
text(W / 2, 92, 'everything except the model call runs on your PC', 18, MUTED);

// Triggers
box(70, 122, 310, 82, 'yellow', 'Ctrl+Shift+Space', ['in any chat box or browser']);
box(410, 122, 310, 82, 'yellow', 'Ctrl+G in Claude Code', ['your prompt as an editor file']);

// The PC frame
const frame = base('rectangle', 40, 238, 720, 930, { strokeColor: MUTED, strokeStyle: 'dashed', roundness: { type: 3 } });
elements.push(frame);
emit(gen.path(roundRect(40, 238, 720, 930, 20), ro(frame, { roughness: 0.4, strokeWidth: 1.6 })), ' stroke-dasharray="10 10"');
text(64, 270, 'on your PC', 19, MUTED, 'left');

// Pipeline
const bx = 135, bw = 520, cx = bx + bw / 2;
box(bx, 290, bw, 84, 'blue', '1  Capture', ['copies your text, then puts your clipboard back']);
box(bx, 414, bw, 84, 'red', '2  Remove secrets', ['API keys, tokens and passwords become [[SECRET_1]]']);
box(bx, 538, bw, 108, 'blue', '3  Add context', ['Claude Code transcript, package.json, Cargo.toml', 'or the prompts you kept in this chat']);
box(bx, 686, bw, 84, 'gray', '4  Cache', ['same prompt again? no request is sent']);
box(bx, 810, bw, 108, 'green', '5  Check every change', ['every quote must exist in your text', 'dropped paths and code are flagged, secrets put back']);
box(bx, 958, bw, 84, 'violet', '6  Popup', ['white card in chat apps, dark panel in terminals']);
box(bx, 1084, 250, 56, 'green', 'Keep: pasted back in place');
box(bx + 262, 1084, 258, 56, 'gray', 'Discard: your text untouched');

arrow([[225, 206], [320, 286]]);
arrow([[565, 206], [470, 286]]);
arrow([[cx, 376], [cx, 410]]);
arrow([[cx, 500], [cx, 534]]);
arrow([[cx, 648], [cx, 682]]);
arrow([[cx, 772], [cx, 806]]);
arrow([[cx, 920], [cx, 954]]);
arrow([[300, 1044], [262, 1080]]);
arrow([[490, 1044], [532, 1080]]);

// The model, outside the PC
const [mStroke, mFill] = C.cyan;
const ell = base('ellipse', 805, 680, 220, 160, { strokeColor: mStroke, backgroundColor: mFill });
elements.push(ell);
emit(gen.ellipse(915, 760, 220, 160, ro(ell, { fill: mFill, fillStyle: 'solid' })));
text(915, 742, 'Free model', 23);
text(915, 770, 'Groq gpt-oss-120b,', 16.5, '#495057');
text(915, 793, 'OpenRouter as fallback', 16.5, '#495057');

arrow([[657, 718], [735, 690], [810, 716]], mStroke);
text(915, 640, 'sends: your prompt + a short', 16, mStroke);
text(915, 661, 'digest, secrets already removed', 16, mStroke);
arrow([[845, 826], [765, 870], [659, 862]], mStroke);
text(915, 878, 'returns: structured JSON,', 16, mStroke);
text(915, 899, 'checked against a fixed contract', 16, mStroke);

const title = 'How Bolt rewrites a prompt: capture, remove secrets, add context, cache, free model, check every change, popup';
const out = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
<title>${title}</title>
<style>@font-face { font-family: 'Excalifont'; src: url(data:font/woff2;base64,${FONT}) format('woff2'); }</style>
<rect width="${W}" height="${H}" rx="18" fill="#ffffff"/>
${svg.join('\n')}
</svg>
`;
fs.writeFileSync(path.join(outDir, 'architecture.svg'), out);

const scene = {
  type: 'excalidraw', version: 2, source: 'https://excalidraw.com',
  elements, appState: { viewBackgroundColor: '#ffffff', gridSize: null }, files: {},
};
fs.writeFileSync(path.join(outDir, 'architecture.excalidraw'), JSON.stringify(scene, null, 2) + '\n');
console.log('svg bytes', out.length, 'elements', elements.length);
