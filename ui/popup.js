const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const KIND_LABEL = {
  structure: "Reorganised",
  clarified: "Made explicit",
  from_answer: "From your answer",
  from_context: "From the conversation",
  typo: "Spelling and grammar",
  removed: "Removed",
  dropped: "Left out",
  scaffolding: "Added by the app",
  other: "Other",
};
const BACKEND_NAME = { groq: "Groq", openrouter: "OpenRouter", opencode: "OpenCode" };
const TEXT_CAP = { light: 300, terminal: 280 };
const CLOSE_MS = 120;
const RESIZE_MS = 160;

const $ = (id) => document.getElementById(id);
const body = document.body;
const stage = $("stage");
const card = document.querySelector(".card");
const out = $("output");
const hl = $("output-hl");
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");

let view = "loading";
let questions = [];
let theme = "light";
let lastSession;
let closeTimer = 0;
let resizeTimer = 0;
let reported = 0;
let fitQueued = false;
let granted = Infinity;

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

function plural(n, word) {
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

function setTheme(t) {
  theme = t === "terminal" ? "terminal" : "light";
  body.classList.toggle("theme-light", theme === "light");
  body.classList.toggle("theme-terminal", theme === "terminal");
  if (theme === "terminal") setSide("docked");
  else if (body.classList.contains("side-docked")) setSide("free");
  orderActions();
}

// Tab follows the DOM, so the buttons are moved rather than reordered with CSS.
function orderActions() {
  const order = theme === "terminal" ? ["primary", "plain", "meta"] : ["meta", "plain", "primary"];
  const rank = (e) => order.findIndex((c) => e.classList.contains(c));
  for (const footer of document.querySelectorAll(".actions")) {
    for (const e of [...footer.children].sort((a, b) => rank(a) - rank(b))) footer.append(e);
  }
}

function setSide(side) {
  for (const s of ["above", "below", "free", "docked"]) body.classList.toggle(`side-${s}`, s === side);
}

function stagePadding() {
  const cs = getComputedStyle(stage);
  return parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom);
}

// Rust caps the window at 70% of the work area, and near a crowded box it grants less; the card must fit
// what was granted, not the current window, or a growing card could never ask for more.
function capCard() {
  const cap = Math.min(Math.floor(screen.availHeight * 0.7), granted) - stagePadding();
  document.documentElement.style.setProperty("--card-max", `${cap}px`);
}

function applyFit(r, asked) {
  if (!r) return;
  setSide(r.side);
  const cap = r.height == null ? Infinity : grantCap(asked, r.height, granted);
  if (cap !== granted) {
    granted = cap;
    capCard();
  }
  if (r.pointer_x != null) document.documentElement.style.setProperty("--pointer-x", `${r.pointer_x}px`);
}

async function fit(cardHeight) {
  if (cardHeight == null) {
    if (card.classList.contains("resizing")) return;
    cardHeight = card.offsetHeight;
  }
  const height = Math.ceil(cardHeight + stagePadding());
  if (height === reported) return;
  reported = height;
  try {
    applyFit(await invoke("fit_popup", { height }), height);
  } catch (_) {
    reported = 0;
  }
}

function queueFit() {
  if (fitQueued) return;
  fitQueued = true;
  requestAnimationFrame(() => {
    fitQueued = false;
    fit();
  });
}

function paintHighlight() {
  const text = out.value;
  const frag = document.createDocumentFragment();
  let at = 0;
  for (const r of tagRanges(text)) {
    if (r.start > at) frag.append(text.slice(at, r.start));
    frag.append(el("span", r.kind, text.slice(r.start, r.end)));
    at = r.end;
  }
  // A pre drops a final empty line that the textarea still shows.
  frag.append(text.slice(at) + (text.endsWith("\n") ? " " : ""));
  hl.replaceChildren(frag);
  hl.scrollTop = out.scrollTop;
}

function sizeEditor() {
  if ($("result").hidden) return;
  const editor = hl.parentElement;
  editor.style.flexBasis = "0px";
  const natural = hl.scrollHeight;
  editor.style.flexBasis = `${Math.min(natural, TEXT_CAP[theme])}px`;
}

function animating() {
  return reducedMotion.matches || body.classList.contains("closed") || body.classList.contains("opening");
}

// The card grows into a window that is already big enough, and the window shrinks only after the card has.
function changeView(apply) {
  const from = card.offsetHeight;
  apply();
  if (animating() || from === 0) return;
  clearTimeout(resizeTimer);
  card.classList.remove("resizing");
  card.style.height = "";
  const to = card.offsetHeight;
  if (Math.abs(to - from) < 2) return;
  card.style.height = `${from}px`;
  void card.offsetHeight;
  card.classList.add("resizing");
  card.style.height = `${to}px`;
  if (to > from) fit(to);
  resizeTimer = setTimeout(() => {
    card.classList.remove("resizing");
    card.style.height = "";
    fit();
  }, RESIZE_MS + 10);
}

function show(name, title) {
  view = name;
  for (const v of document.querySelectorAll(".view")) v.hidden = v.id !== name;
  $("title").textContent = title;
  body.classList.toggle("is-loading", name === "loading");
  if (name !== "result") $("count").textContent = "";
}

function open() {
  clearTimeout(closeTimer);
  closeTimer = 0;
  reported = 0;
  granted = Infinity;
  capCard();
  body.classList.remove("closing", "closed", "opening");
  if (reducedMotion.matches) return;
  void body.offsetWidth;
  body.classList.add("opening");
}

// Once Esc or Keep has started closing, no key or button may act on the session, least of all send its text.
function closing() {
  return closeTimer !== 0 || body.classList.contains("closed");
}

function closeThen(command) {
  if (closing()) return;
  const session = lastSession ?? null;
  body.classList.add("closing");
  closeTimer = setTimeout(() => {
    closeTimer = 0;
    body.classList.replace("closing", "closed");
    invoke(command, { session }).catch(() => {});
  }, reducedMotion.matches ? 0 : CLOSE_MS);
}

function renderQuestions(qs) {
  questions = qs;
  const form = $("qform");
  form.replaceChildren();
  qs.forEach((q, i) => {
    const row = el("div", "q");
    const label = el("label", null, q.text);
    label.htmlFor = `q${i}`;
    const input = el("input");
    input.id = `q${i}`;
    input.autocomplete = "off";
    row.append(label);
    if (q.why) row.append(el("span", "why", q.why));
    row.append(input);
    form.append(row);
  });
  show("questions", "Before rewriting, a few questions");
}

function flagReason(reason) {
  if (reason === "dropped") return "You wrote this, but the result left it out - add it back before keeping";
  if (reason === "not in the conversation") return "Not in the conversation - check this before keeping";
  return "Not in your text - check this before keeping";
}

function changeItem(c) {
  const label = KIND_LABEL[c.kind] ?? c.kind;
  if (theme === "terminal") {
    const { sym, tone } = diffSymbol(c.kind, false);
    const li = el("li", `tone-${tone}`, `${sym} ${c.summary}`);
    li.title = label;
    return li;
  }
  const li = el("li", `tone-${pillTone(c.kind)}`);
  li.append(el("i", "dot"), el("span", "sr-only", `${label}: `), el("span", null, c.summary));
  li.title = c.source_quote ? `${label}: "${c.source_quote}"` : label;
  return li;
}

function flagItem(c, reason) {
  const li = el("li");
  if (theme === "terminal") {
    li.append(`${diffSymbol(c.kind, true).sym} ${c.summary}   `, el("span", "why", flagReason(reason)));
  } else {
    li.append(el("strong", null, c.summary), el("span", "why", flagReason(reason)));
  }
  if (c.source_quote) li.title = `"${c.source_quote}"`;
  return li;
}

function quotaText(r) {
  if (r.from_cache) return theme === "terminal" ? "cache" : "From cache";
  const q = r.quota;
  const known = q && q.remaining != null && q.limit != null;
  if (theme === "terminal") return known ? `${q.remaining}/${q.limit}` : "";
  const name = BACKEND_NAME[r.backend] ?? r.backend;
  return known ? `${name}, ${q.remaining} of ${q.limit} left today` : name;
}

function renderResult(r) {
  const flagged = new Map(r.flags.map((f) => [f.change_index, f.reason]));
  const flags = $("flags");
  const changes = $("changes");
  flags.replaceChildren();
  changes.replaceChildren();
  r.changes.forEach((c, i) => {
    if (flagged.has(i)) flags.append(flagItem(c, flagged.get(i)));
    else changes.append(changeItem(c));
  });
  document.querySelector(".changes-box").hidden = r.changes.length === 0;
  const chip = contextChip(r.context_label);
  $("context").hidden = !chip;
  $("context-label").textContent = chip ?? "";
  $("context-label").title = chip ?? "";

  const n = flagged.size;
  if (theme === "terminal") {
    show("result", r.from_cache ? "from cache" : [r.backend, r.model].filter(Boolean).join(" · "));
    $("count").textContent = quotaText(r);
    $("meta").textContent = `changes ${r.changes.length}`;
  } else {
    show("result", n ? "Improved, with changes to check" : "Improved prompt");
    $("count").textContent = n ? `${n} to check` : plural(r.changes.length, "change");
    $("meta").textContent = quotaText(r);
  }

  out.value = r.text;
  paintHighlight();
  sizeEditor();
  document.querySelector(".changes-box").scrollTop = 0;
}

function render(state) {
  if (!state) return;
  const fresh = state.session !== lastSession;
  // A late payload for the session being closed must not bring it back.
  if (closeTimer && !fresh) return;
  lastSession = state.session;
  setTheme(state.theme);
  if (fresh || body.classList.contains("closed")) open();
  // Rust may have resized the window for this state, so the height is reported again even if unchanged.
  reported = 0;
  changeView(() => {
    switch (state.kind) {
      case "loading":
        show("loading", "Improving your prompt");
        break;
      case "questions":
        renderQuestions(state.questions);
        break;
      case "result":
        renderResult(state);
        break;
      case "confirm":
        $("confirm-preview").textContent = state.preview + (state.chars > state.preview.length ? "\n..." : "");
        $("confirm-preview").scrollTop = 0;
        $("confirm-meta").textContent = `${state.chars} characters`;
        show("confirm", "Send this text?");
        break;
      case "error":
        $("error-text").textContent = state.message;
        $("error-text").scrollTop = 0;
        show("error", "Nothing was changed");
        break;
    }
  });
  focusView();
  queueFit();
}

function focusView() {
  if (view === "questions") {
    // Focus scrolls the field into view while the card is still short, hiding the question above it.
    $("q0")?.focus({ preventScroll: true });
    $("qform").scrollTop = 0;
  }
  else if (view === "confirm") $("send").focus();
  else if (view === "error") $("close").focus();
  else if (view === "result") {
    // Setting the value put the caret at the end and scrolled there; the caret moves back, but the scroll does not.
    out.focus({ preventScroll: true });
    out.setSelectionRange(0, 0);
    out.scrollTop = 0;
    hl.scrollTop = 0;
  }
}

function answers(skipAll) {
  return questions.map((q, i) => {
    const value = skipAll ? "" : $(`q${i}`).value.trim();
    return { question_id: q.id, question: q.text, text: value || null };
  });
}

async function send(skipAll) {
  changeView(() => show("loading", "Improving your prompt"));
  try {
    await invoke("submit_answers", { answers: answers(skipAll) });
  } catch (e) {
    render({ kind: "error", message: String(e), theme, session: lastSession });
  }
}

async function keep() {
  if (closing()) return;
  body.classList.add("closed");
  try {
    await invoke("keep", { text: out.value, session: lastSession ?? null });
  } catch (_) {
    if (body.classList.contains("closed")) open();
  }
}

const discard = () => closeThen("discard");

$("skip").addEventListener("click", () => closing() || send(true));
$("continue").addEventListener("click", () => closing() || send(false));
$("qform").addEventListener("submit", (e) => {
  e.preventDefault();
  if (!closing()) send(false);
});
$("keep").addEventListener("click", keep);
$("context-drop").addEventListener("click", () => {
  if (closing()) return;
  changeView(() => show("loading", "Improving your prompt"));
  invoke("drop_context", { session: lastSession ?? null }).catch((e) =>
    render({ kind: "error", message: String(e), theme, session: lastSession }),
  );
});
$("discard").addEventListener("click", discard);
$("close").addEventListener("click", discard);
$("cancel").addEventListener("click", discard);
$("send").addEventListener("click", () => {
  if (closing()) return;
  changeView(() => show("loading", "Improving your prompt"));
  invoke("confirm_send").catch((e) => render({ kind: "error", message: String(e), theme, session: lastSession }));
});

out.addEventListener("input", () => {
  paintHighlight();
  sizeEditor();
});
out.addEventListener("scroll", () => {
  hl.scrollTop = out.scrollTop;
});
stage.addEventListener("animationend", (e) => {
  if (e.target === stage) body.classList.remove("opening");
});
window.addEventListener("resize", () => {
  capCard();
  sizeEditor();
});
new ResizeObserver(queueFit).observe(card);

document.addEventListener("keydown", (e) => {
  if (closing()) {
    if (e.key === "Escape" || (e.key === "Enter" && e.ctrlKey)) e.preventDefault();
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    discard();
  } else if (e.key === "Enter" && e.ctrlKey) {
    e.preventDefault();
    if (view === "result") keep();
    else if (view === "questions") send(false);
    else if (view === "confirm") $("send").click();
  }
});

listen("popup-state", (e) => render(e.payload));
invoke("current_state").then(render).catch(() => {});
