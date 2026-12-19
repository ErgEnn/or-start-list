/**
 * Excel sheet names for `names`, in the same order: at most 31 characters, none of \ / ? * [ ] :
 * and no two alike (Excel ignores case). Two groups that share a name both get a sheet.
 */
export function uniqueSheetNames(names: string[], taken: string[] = []) {
  const used = new Set(taken.map((name) => name.toLowerCase()));
  return names.map((name) => {
    const base = name.replace(/[\\/?*[\]:]/g, " ").trim() || "-";
    for (let n = 1; ; n += 1) {
      const suffix = n === 1 ? "" : ` (${n})`;
      const candidate = base.slice(0, 31 - suffix.length).trimEnd() + suffix;
      if (!used.has(candidate.toLowerCase())) {
        used.add(candidate.toLowerCase());
        return candidate;
      }
    }
  });
}
