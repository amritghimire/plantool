type Op = { t: " " | "+" | "-"; s: string };

const CONTEXT = 3;

/** Unified diff of two plan revisions: only changed lines and a few lines around them. */
export function revisionDiff(before: string, after: string): string {
  if (before === after) return "";
  const a = before.split("\n");
  const b = after.split("\n");
  const ops: Op[] = [];
  if (a.length * b.length > 4_000_000) {
    a.forEach((s) => ops.push({ t: "-", s }));
    b.forEach((s) => ops.push({ t: "+", s }));
  } else {
    const rows = Array.from({ length: a.length + 1 }, () => new Uint32Array(b.length + 1));
    for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--) rows[i][j] = a[i] === b[j] ? rows[i + 1][j + 1] + 1 : Math.max(rows[i + 1][j], rows[i][j + 1]);
    let i = 0, j = 0;
    while (i < a.length || j < b.length) {
      if (i < a.length && j < b.length && a[i] === b[j]) { ops.push({ t: " ", s: a[i++] }); j++; }
      else if (i < a.length && (j === b.length || rows[i + 1][j] >= rows[i][j + 1])) ops.push({ t: "-", s: a[i++] });
      else ops.push({ t: "+", s: b[j++] });
    }
  }
  const out: string[] = [];
  let k = 0, oldLine = 1, newLine = 1;
  while (k < ops.length) {
    if (ops[k].t === " ") { k++; oldLine++; newLine++; continue; }
    const start = Math.max(0, k - CONTEXT);
    let end = k;
    // Extend through changes and any gap short enough to join the next change.
    while (end < ops.length) {
      if (ops[end].t !== " ") { end++; continue; }
      let gap = end;
      while (gap < ops.length && ops[gap].t === " ") gap++;
      if (gap === ops.length || gap - end > CONTEXT * 2) { end = Math.min(gap, end + CONTEXT); break; }
      end = gap;
    }
    const lead = k - start;
    const hunk = ops.slice(start, end);
    const oldCount = hunk.filter((o) => o.t !== "+").length;
    const newCount = hunk.filter((o) => o.t !== "-").length;
    out.push(`@@ -${oldLine - lead},${oldCount} +${newLine - lead},${newCount} @@`);
    hunk.forEach((o) => out.push(`${o.t}${o.s}`));
    oldLine += oldCount - lead;
    newLine += newCount - lead;
    k = end;
  }
  return out.join("\n");
}
