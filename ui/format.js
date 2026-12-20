const TAG_OR_HEADING = /<\/?[A-Za-z_][\w-]*>|^#.*$/gm;

function tagRanges(text) {
  const ranges = [];
  for (const m of text.matchAll(TAG_OR_HEADING)) {
    ranges.push({ start: m.index, end: m.index + m[0].length, kind: m[0][0] === "#" ? "heading" : "tag" });
  }
  return ranges;
}

const SYMBOLS = {
  from_answer: { sym: ">", tone: "answer" },
  from_context: { sym: ">", tone: "answer" },
  scaffolding: { sym: "+", tone: "add" },
  other: { sym: "+", tone: "add" },
  removed: { sym: "-", tone: "removed" },
  dropped: { sym: "-", tone: "removed" },
};

function diffSymbol(kind, flagged) {
  if (flagged) return { sym: "!", tone: "flag" };
  return SYMBOLS[kind] || { sym: "~", tone: "dim" };
}

const PILL_TONES = {
  structure: "ink",
  clarified: "ink",
  from_answer: "answer",
  from_context: "answer",
  scaffolding: "app",
  other: "app",
};

function pillTone(kind) {
  return PILL_TONES[kind] || "muted";
}

// Rust grants exactly what was asked unless the box leaves less room, so only a short grant caps the card.
// A capped card asks for exactly its cap and gets it; only asking for less shows it no longer needs one.
function grantCap(asked, got, current) {
  if (got < asked - 0.5) return got;
  return asked < current - 0.5 ? Infinity : current;
}

function contextChip(label) {
  return label ? `Follow-up to: ${label}` : null;
}

if (typeof module !== "undefined") module.exports = { tagRanges, diffSymbol, pillTone, grantCap, contextChip };
