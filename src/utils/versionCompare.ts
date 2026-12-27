/** Numeric parts of a version label such as "v1.3.2b" → [1, 3, 2]. Null when there are none. */
function parts(label: string | null | undefined): number[] | null {
  const m = (label ?? '').match(/\d+(?:\.\d+)*/);
  return m ? m[0].split('.').map(Number) : null;
}

/** -1, 0 or 1 when both labels have numeric versions; null when either cannot be compared. */
export function compareVersionLabels(a: string | null | undefined, b: string | null | undefined): number | null {
  const x = parts(a);
  const y = parts(b);
  if (!x || !y) return null;
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d) return d < 0 ? -1 : 1;
  }
  return 0;
}

/** A warning for the update review step, or null when the chosen build looks right. */
export function updateVersionWarning(picked: string | null | undefined, installed: string | null | undefined, announced: string | null | undefined): string | null {
  const vsInstalled = compareVersionLabels(picked, installed);
  if (vsInstalled === -1) return `This build (${picked}) looks older than the installed version (${installed}). Check you chose the new download.`;
  if (vsInstalled === 0) return `This build reports the same version as the one installed (${installed}).`;
  if (announced && compareVersionLabels(picked, announced) === -1) {
    return `The available update is ${announced}, but this build reports ${picked}.`;
  }
  return null;
}
