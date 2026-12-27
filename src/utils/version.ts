/** Parse dotted version segments (e.g. 0.17.91 → [0,17,91]). */
function parseParts(v: string): number[] | null {
  const s = v.trim().replace(/^[vV]/, '');
  if (!s) return null;
  const parts = s.split(/[.\-_]/).filter(Boolean);
  if (parts.length === 0) return null;
  const nums: number[] = [];
  for (const p of parts) {
    if (!/^\d+$/.test(p)) return null;
    nums.push(Number(p));
  }
  return nums;
}

/**
 * Basic label hygiene before peer checks (scraped junk, bare integers).
 * Mirrors the loose half of backend `normalize_scraped_version` / `is_plausible_version`.
 */
export function isPlausibleVersion(v: string | null | undefined): boolean {
  if (!v) return false;
  const s = v.trim().replace(/^[vV]/, '');
  if (!s || s.length > 32) return false;
  if (/^\d{1,3}$/.test(s)) return false;
  if (!/\d/.test(s)) return false;
  if (!/^[A-Za-z0-9._-]+$/.test(s)) return false;
  if (/[.\-_]/.test(s)) return s.length >= 3;
  return s.length >= 6;
}

/**
 * Is this remote label a plausible peer of the installed build?
 * Rejects itch/HTML noise like `813.02` when the install is `0.17.91`.
 * Aligns with `updates::is_plausible_remote_version` in Rust.
 */
export function isPlausibleRemoteVersion(
  remote: string | null | undefined,
  current?: string | null
): boolean {
  if (!isPlausibleVersion(remote)) return false;
  const rp = parseParts(remote!);
  if (!rp) return false;
  if ((rp[0] ?? 0) >= 100) return false;
  if (rp.some((seg) => seg >= 200)) return false;
  if (remote === "5.744.266" || remote?.includes(".744.266")) return false;

  const cur = current?.trim();
  if (!cur) {
    return rp.length >= 2 && rp[0]! <= 20;
  }
  const cp = parseParts(cur);
  if (!cp) {
    return rp.length >= 2 && rp[0]! <= 20;
  }
  const r0 = rp[0] ?? 0;
  const c0 = cp[0] ?? 0;
  if (r0 === c0) return true;
  if (r0 === c0 + 1) return true;
  if (r0 === 0 && c0 === 0) return true;
  return false;
}
