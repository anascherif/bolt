const fs = require('fs');
const rough = require('roughjs/bundled/rough.cjs.js');

const gen = rough.generator();
const font = (w) => fs.readFileSync(`node_modules/@fontsource/kalam/files/kalam-latin-${w}-normal.woff2`).toString('base64');
const W = 900, H = 1100;
const INK = '#1e1e1e';
let seed = 7;
const opts = (o = {}) => ({ roughness: 1.1, bowing: 1, stroke: INK, strokeWidth: 1.6, seed: seed++, ...o });

const out = [];
function paths(drawable, extra = '') {
  for (const p of gen.toPaths(drawable)) {
    out.push(`<path d="${p.d}" stroke="${p.stroke}" stroke-width="${p.strokeWidth}" fill="${p.fill || 'none'}" stroke-linecap="round" stroke-linejoin="round"${extra}/>`);
  }
}
function esc(s) { return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;'); }
function text(x, y, s, size = 17, weight = 400, anchor = 'middle', fill = INK) {
  out.push(`<text x="${x}" y="${y}" font-family="Kalam" font-size="${size}" font-weight="${weight}" text-anchor="${anchor}" fill="${fill}">${esc(s)}</text>`);
}
function box(x, y, w, h, fill, title, lines = []) {
  paths(gen.rectangle(x, y, w, h, opts({ fill, fillStyle: 'hachure', hachureGap: 7, fillWeight: 1.2 })));
  const top = y + h / 2 - (lines.length * 21) / 2 + 6;
  text(x + w / 2, top, title, 21, 700);
  lines.forEach((l, i) => text(x + w / 2, top + 24 + i * 21, l, 16.5));
}
function arrow(x1, y1, x2, y2, o = {}) {
  paths(gen.line(x1, y1, x2, y2, opts(o)));
  const a = Math.atan2(y2 - y1, x2 - x1), L = 13;
  for (const s of [-0.45, 0.45]) {
    paths(gen.line(x2, y2, x2 - L * Math.cos(a + s), y2 - L * Math.sin(a + s), opts({ roughness: 0.6, ...o })));
  }
}
function curveArrow(pts, o = {}) {
  paths(gen.curve(pts, opts(o)));
  const [x1, y1] = pts[pts.length - 2], [x2, y2] = pts[pts.length - 1];
  const a = Math.atan2(y2 - y1, x2 - x1), L = 13;
  for (const s of [-0.45, 0.45]) {
    paths(gen.line(x2, y2, x2 - L * Math.cos(a + s), y2 - L * Math.sin(a + s), opts({ roughness: 0.6, ...o })));
  }
}

const YELLOW = '#ffec99', BLUE = '#a5d8ff', RED = '#ffc9c9', GREEN = '#b2f2bb', VIOLET = '#d0bfff', GRAY = '#e9ecef', CYAN = '#99e9f2';

text(W / 2, 48, 'How Bolt rewrites a prompt', 32, 700);

box(70, 84, 330, 78, YELLOW, 'Ctrl+Shift+Space', ['in any chat box or browser']);
box(450, 84, 330, 78, YELLOW, 'Ctrl+G in Claude Code', ['your prompt as an editor file']);

paths(gen.rectangle(40, 190, 590, 885, opts({ roughness: 0.6, stroke: '#868e96' })), ' stroke-dasharray="10 9"');
text(60, 222, 'on your PC', 19, 700, 'start', '#868e96');

const cx = 335, bx = 95, bw = 480, bh = 82;
arrow(235, 162, 300, 236);
arrow(615, 162, 380, 236);

const steps = [
  [240, BLUE, '1  Capture', ['copies your text, puts your clipboard back']],
  [362, RED, '2  Remove secrets', ['API keys, tokens and passwords become [[SECRET_1]]']],
  [484, BLUE, '3  Add context', ['Claude Code transcript + package.json, Cargo.toml', 'or the prompts you kept in this chat']],
  [606, GRAY, '4  Cache', ['same prompt again? no request is sent']],
  [748, GREEN, '5  Check every change', ['each quote must exist in your text', 'dropped paths and code are flagged, secrets put back']],
];
for (const [y, fill, title, lines] of steps) box(bx, y, bw, lines.length > 1 ? bh + 18 : bh, fill, title, lines);
arrow(cx, 322, cx, 360);
arrow(cx, 444, cx, 482);
arrow(cx, 584, cx, 604);

paths(gen.ellipse(765, 712, 230, 150, opts({ fill: CYAN, fillStyle: 'hachure', hachureGap: 7 })));
text(765, 690, 'Free model', 21, 700);
text(765, 714, 'Groq gpt-oss-120b', 16.5);
text(765, 736, 'falls back to', 15);
text(765, 757, 'OpenRouter free models', 16.5);

curveArrow([[575, 646], [640, 636], [688, 660]]);
text(770, 596, 'prompt + short digest,', 15);
text(770, 614, 'secrets already removed', 15);
curveArrow([[705, 776], [655, 800], [580, 800]]);
text(770, 830, 'structured JSON', 15);
text(770, 848, 'against a fixed contract', 15);

arrow(cx, 688, cx, 746);

box(bx, 888, bw, bh, VIOLET, '6  Popup', ['white card in chat apps, dark panel in terminals']);
arrow(cx, 848, cx, 886);

box(80, 1000, 250, 44, GREEN, '', []);
text(205, 1029, 'Keep: pasted back in place', 17, 700);
box(345, 1000, 260, 44, GRAY, '', []);
text(475, 1029, 'Discard: your text untouched', 17, 700);
arrow(270, 970, 210, 998);
arrow(400, 970, 470, 998);

const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
<title>How Bolt rewrites a prompt: capture, remove secrets, add context, cache, free model, check every change, popup</title>
<style>
@font-face { font-family: 'Kalam'; font-weight: 400; src: url(data:font/woff2;base64,${font(400)}) format('woff2'); }
@font-face { font-family: 'Kalam'; font-weight: 700; src: url(data:font/woff2;base64,${font(700)}) format('woff2'); }
</style>
<rect width="${W}" height="${H}" rx="18" fill="#ffffff"/>
${out.join('\n')}
</svg>`;
fs.writeFileSync(process.argv[2] || 'architecture.svg', svg);
console.log('bytes', svg.length);
