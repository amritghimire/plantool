import { revisionDiff } from "./revisionDiff";

it("shows changed tasks with a hunk header", () => {
  const result = revisionDiff("# Plan\n- [ ] A", "# Plan\n- [x] A\n- [ ] B");
  expect(result.split("\n")).toEqual(["@@ -1,2 +1,3 @@", " # Plan", "-- [ ] A", "+- [x] A", "+- [ ] B"]);
});

it("hides unchanged lines far from any change", () => {
  const lines = Array.from({ length: 30 }, (_, i) => `line ${i + 1}`);
  const after = [...lines];
  after[1] = "changed 2";
  after[27] = "changed 28";
  const result = revisionDiff(lines.join("\n"), after.join("\n")).split("\n");
  expect(result).toContain("@@ -1,5 +1,5 @@");
  expect(result).toContain("@@ -25,6 +25,6 @@");
  expect(result).not.toContain(" line 15");
  expect(result).toContain("+changed 28");
});

it("is empty when nothing changed", () => {
  expect(revisionDiff("same", "same")).toBe("");
});
