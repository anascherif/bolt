const assert = require("node:assert/strict");
const { tagRanges, diffSymbol, pillTone, grantCap, contextChip } = require("../../ui/format.js");

const tests = {
  "context chip names the conversation"() {
    assert.equal(contextChip("Habit tracker"), "Follow-up to: Habit tracker");
  },
  "no label means no chip"() {
    assert.equal(contextChip(""), null);
    assert.equal(contextChip(null), null);
  },
  "facts from the conversation look like facts from answers"() {
    assert.deepEqual(diffSymbol("from_context", false), { sym: ">", tone: "answer" });
    assert.equal(pillTone("from_context"), "answer");
  },
  "a full grant leaves the card free to grow"() {
    assert.equal(grantCap(400, 400, Infinity), Infinity);
  },
  "a short grant caps the card"() {
    assert.equal(grantCap(553, 360, Infinity), 360);
  },
  "a card resting at its cap keeps the cap"() {
    assert.equal(grantCap(360, 360, 360), 360);
  },
  "a card that shrank below its cap is freed"() {
    assert.equal(grantCap(300, 300, 360), Infinity);
  },
  "tag ranges cover open and close tags"() {
    assert.deepEqual(tagRanges("<task>\nX\n</task>"), [
      { start: 0, end: 6, kind: "tag" },
      { start: 9, end: 16, kind: "tag" },
    ]);
  },
  "text that only looks like a tag is not a tag"() {
    assert.deepEqual(tagRanges("a < b > c"), []);
  },
  "heading lines are ranges"() {
    assert.deepEqual(tagRanges("# Goal\ntext"), [{ start: 0, end: 6, kind: "heading" }]);
  },
  "tag_ranges_follow_edits"() {
    const before = tagRanges("<task>Rename</task>");
    const after = tagRanges("<task>new Rename</task>");
    assert.equal(after[1].start, before[1].start + 4);
    assert.equal(after[1].end, before[1].end + 4);
  },
  "tags with dashes and underscores count"() {
    assert.deepEqual(tagRanges("<ask_first></working-rules>").map((r) => [r.start, r.end]), [[0, 11], [11, 27]]);
  },
  "diff symbols per kind"() {
    assert.deepEqual(diffSymbol("structure", false), { sym: "~", tone: "dim" });
    assert.deepEqual(diffSymbol("clarified", false), { sym: "~", tone: "dim" });
    assert.deepEqual(diffSymbol("typo", false), { sym: "~", tone: "dim" });
    assert.deepEqual(diffSymbol("from_answer", false), { sym: ">", tone: "answer" });
    assert.deepEqual(diffSymbol("scaffolding", false), { sym: "+", tone: "add" });
    assert.deepEqual(diffSymbol("other", false), { sym: "+", tone: "add" });
    assert.deepEqual(diffSymbol("removed", false), { sym: "-", tone: "removed" });
    assert.deepEqual(diffSymbol("dropped", false), { sym: "-", tone: "removed" });
    for (const kind of ["structure", "from_answer", "scaffolding", "dropped"]) {
      assert.deepEqual(diffSymbol(kind, true), { sym: "!", tone: "flag" });
    }
  },
  "pill tones per kind"() {
    assert.equal(pillTone("structure"), "ink");
    assert.equal(pillTone("clarified"), "ink");
    assert.equal(pillTone("from_answer"), "answer");
    assert.equal(pillTone("scaffolding"), "app");
    assert.equal(pillTone("other"), "app");
    assert.equal(pillTone("typo"), "muted");
    assert.equal(pillTone("removed"), "muted");
    assert.equal(pillTone("dropped"), "muted");
  },
};

let failed = 0;
for (const [name, fn] of Object.entries(tests)) {
  try {
    fn();
    console.log(`ok   ${name}`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${name}\n     ${e.message.split("\n")[0]}`);
  }
}
console.log(`${Object.keys(tests).length - failed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
