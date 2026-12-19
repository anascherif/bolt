const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const KIND_LABEL = {
  structure: "Reorganised",
  clarified: "Made explicit",
  from_answer: "From your answer",
  typo: "Spelling and grammar",
  removed: "Removed",
  dropped: "Left out",
  scaffolding: "Added by the app",
  other: "Other",
};

const $ = (id) => document.getElementById(id);
let view = "loading";
let questions = [];

function show(name, title) {
  view = name;
  for (const v of document.querySelectorAll(".view")) v.hidden = v.id !== name;
  $("title").textContent = title;
}

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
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
  $("q0")?.focus();
}

function renderResult(r) {
  const flagged = new Map(r.flags.map((f) => [f.change_index, f.reason]));
  const list = $("changes");
  list.replaceChildren();
  r.changes.forEach((c, i) => {
    const li = el("li");
    li.dataset.kind = c.kind;
    li.append(el("span", "kind", KIND_LABEL[c.kind] ?? c.kind), el("div", null, c.summary));
    if (c.source_quote) li.append(el("span", "quote", `"${c.source_quote}"`));
    if (flagged.has(i)) {
      li.classList.add("flagged");
      const why = flagged.get(i) === "dropped"
        ? "You wrote this, but the result left it out - add it back before keeping"
        : "Not in your text - check this before keeping";
      li.append(el("span", "flag", why));
    }
    list.append(li);
  });
  const n = flagged.size;
  $("changes-title").textContent = n ? `What changed (${n} to check)` : `What changed (${r.changes.length})`;
  $("changes-box").hidden = r.changes.length === 0;

  const out = $("output");
  out.value = r.text;
  const parts = [r.from_cache ? "from cache" : r.backend];
  if (r.model) parts.push(r.model);
  if (r.quota?.remaining != null && r.quota?.limit != null) parts.push(`${r.quota.remaining}/${r.quota.limit} requests left`);
  $("meta").textContent = parts.join(", ");
  show("result", n ? "Improved, with changes to check" : "Improved prompt");
  out.focus();
  out.setSelectionRange(0, 0);
  out.scrollTop = 0;
  $("changes-box").scrollTop = 0;
}

function render(state) {
  if (!state) return;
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
      $("confirm-meta").textContent = `${state.chars} characters`;
      show("confirm", "Send this text?");
      $("send").focus();
      break;
    case "error":
      $("error-text").textContent = state.message;
      show("error", "Nothing was changed");
      $("close").focus();
      break;
  }
}

function answers(skipAll) {
  return questions.map((q, i) => {
    const value = skipAll ? "" : $(`q${i}`).value.trim();
    return { question_id: q.id, question: q.text, text: value || null };
  });
}

async function send(skipAll) {
  show("loading", "Improving your prompt");
  try {
    await invoke("submit_answers", { answers: answers(skipAll) });
  } catch (e) {
    render({ kind: "error", message: String(e) });
  }
}

async function keep() {
  try {
    await invoke("keep", { text: $("output").value });
  } catch (_) {
    // keep() reports its own error through popup-state
  }
}

const discard = () => invoke("discard");

$("skip").addEventListener("click", () => send(true));
$("continue").addEventListener("click", () => send(false));
$("qform").addEventListener("submit", (e) => { e.preventDefault(); send(false); });
$("keep").addEventListener("click", keep);
$("discard").addEventListener("click", discard);
$("close").addEventListener("click", discard);
$("cancel").addEventListener("click", discard);
$("send").addEventListener("click", () => {
  show("loading", "Improving your prompt");
  invoke("confirm_send").catch((e) => render({ kind: "error", message: String(e) }));
});

document.addEventListener("keydown", (e) => {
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
