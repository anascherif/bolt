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
  scaffolding: "app",
  other: "app",
};

function pillTone(kind) {
  return PILL_TONES[kind] || "muted";
}

if (typeof module !== "undefined") module.exports = { tagRanges, diffSymbol, pillTone };
