import { isTauri } from "./api";

export interface ReleaseAsset {
  name: string;
  browser_download_url: string;
  size: number;
  digest?: string | null;
}

export interface UpdateInfo {
  tag: string;
  version: string;
  name: string;
  url: string;
  publishedAt: string;
  prerelease: boolean;
  notes: string;
  asset: ReleaseAsset | null;
  sha256: string | null;
  checksumsUrl: string | null;
}

export interface UpdateCheckResult {
  checkedAt: number;
  currentVersion: string;
  update: UpdateInfo | null;
  error?: string;
}

const REPO_RELEASES_URL = "https://api.github.com/repos/Omidos/FluxZip/releases?per_page=10";
// v3 could contain a CLI download incorrectly selected for the desktop app.
const CACHE_KEY = "fluxzip-update-check-v4";
const CACHE_TTL_MS = 6 * 60 * 60 * 1000; // 6 hours

interface GitHubRelease {
  tag_name: string;
  name?: string;
  html_url: string;
  published_at?: string;
  prerelease: boolean;
  draft: boolean;
  body?: string;
  assets?: ReleaseAsset[];
}

interface Semver { core: [number, number, number]; prerelease: string[]; }

function parseSemver(input: string): Semver | null {
  const m = input.trim().match(/^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/i);
  if (!m) return null;
  const core: [number, number, number] = [Number(m[1]), Number(m[2]), Number(m[3])];
  if (core.some((value) => !Number.isSafeInteger(value))) return null;
  const prerelease = m[4]?.split(".") ?? [];
  if (prerelease.some((part) => /^\d+$/.test(part) && part.length > 1 && part.startsWith("0"))) return null;
  return { core, prerelease };
}

export function compareVersions(a: string, b: string): number {
  const pa = parseSemver(a);
  const pb = parseSemver(b);
  if (!pa || !pb) return 0;
  for (let i = 0; i < 3; i++) {
    if (pa.core[i] !== pb.core[i]) return pa.core[i] < pb.core[i] ? -1 : 1;
  }
  if (!pa.prerelease.length || !pb.prerelease.length) {
    return pa.prerelease.length === pb.prerelease.length ? 0 : pa.prerelease.length ? -1 : 1;
  }
  for (let i = 0; i < Math.min(pa.prerelease.length, pb.prerelease.length); i++) {
    const left = pa.prerelease[i], right = pb.prerelease[i];
    if (left === right) continue;
    const ln = /^\d+$/.test(left), rn = /^\d+$/.test(right);
    if (ln !== rn) return ln ? -1 : 1;
    if (ln && left.length !== right.length) return left.length < right.length ? -1 : 1;
    return left < right ? -1 : 1;
  }
  return Math.sign(pa.prerelease.length - pb.prerelease.length);
}

const linuxPortable = /linux-x64-portable\.tar\.gz$/i;

function pickAssetForOs(assets: ReleaseAsset[] | undefined, os: string): ReleaseAsset | null {
  if (!assets || !assets.length) return null;
  const matchers: Record<string, RegExp[]> = {
    // Bare fluxzip-linux-x64 / windows / macos binaries are CLI artifacts,
    // not desktop installers. Prefer a Linux portable package without admin.
    linux: [linuxPortable, /amd64\.deb$/i],
    windows: [/x64-setup\.exe$/i],
    macos: [/universal\.dmg$/i],
    android: [/android-arm64\.apk$/i, /\.apk$/i],
  };
  for (const re of matchers[os] ?? []) {
    const found = assets.find((a) => re.test(a.name));
    if (found) return found;
  }
  return null;
}

function readCachedResult(currentVersion: string, os: string): UpdateCheckResult | null {
  try {
    const raw = localStorage.getItem(`${CACHE_KEY}:${os}`);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as UpdateCheckResult;
    if (parsed.currentVersion !== currentVersion) return null;
    if (Date.now() - parsed.checkedAt > CACHE_TTL_MS) return null;
    return parsed;
  } catch {
    return null;
  }
}

function writeCachedResult(result: UpdateCheckResult, os: string): void {
  try {
    localStorage.setItem(`${CACHE_KEY}:${os}`, JSON.stringify(result));
  } catch {
    /* ignore storage errors */
  }
}

export function extractSha256(digest?: string | null): string | null {
  if (!digest) return null;
  const match = digest.trim().match(/^sha256:([a-f0-9]{64})$/i);
  return match ? match[1].toLowerCase() : null;
}

export function verifyCommandForOs(os: string, fileName: string): string {
  const safeName = fileName.replace(/["`$\\]/g, "");
  if (os === "linux") return `sha256sum "${safeName}"`;
  if (os === "macos") return `shasum -a 256 "${safeName}"`;
  if (os === "windows") return `Get-FileHash "${safeName}" -Algorithm SHA256`;
  return "";
}

export async function checkForUpdates(
  currentVersion: string,
  os: string,
  force = false,
): Promise<UpdateCheckResult> {
  if (!force) {
    const cached = readCachedResult(currentVersion, os);
    if (cached) return cached;
  }

  try {
    const res = await fetch(REPO_RELEASES_URL, {
      headers: { Accept: "application/vnd.github+json" },
    });
    if (!res.ok) {
      throw new Error(`HTTP ${res.status}`);
    }
    const releases = (await res.json()) as GitHubRelease[];
    const candidates = releases
      .filter((r) => !r.draft && parseSemver(r.tag_name) !== null)
      .sort((a, b) => compareVersions(b.tag_name, a.tag_name));

    const newer = candidates.filter((r) => compareVersions(r.tag_name, currentVersion) > 0);
    // Prefer the newest release carrying a package for this platform. Preserve
    // the informational release-page fallback when no newer package matches.
    const portable = os === "linux"
      ? newer.find((r) => r.assets?.some((asset) => linuxPortable.test(asset.name)))
      : undefined;
    const newest = portable ?? newer.find((r) => pickAssetForOs(r.assets, os) !== null) ?? newer[0];
    const hasNewer = newest !== undefined;
    const matchedAsset = hasNewer ? pickAssetForOs(newest.assets, os) : null;
    const checksumsAsset = hasNewer
      ? newest.assets?.find((a) => /^SHA256SUMS\.txt$/i.test(a.name)) ?? null
      : null;
    const update: UpdateInfo | null = hasNewer
      ? {
          tag: newest.tag_name,
          version: newest.tag_name.replace(/^v/i, ""),
          name: newest.name || newest.tag_name,
          url: newest.html_url,
          publishedAt: newest.published_at || "",
          prerelease: newest.prerelease,
          notes: (newest.body || "").split("\n").slice(0, 4).join(" ").trim(),
          asset: matchedAsset,
          sha256: extractSha256(matchedAsset?.digest),
          checksumsUrl: checksumsAsset?.browser_download_url ?? null,
        }
      : null;

    const result: UpdateCheckResult = {
      checkedAt: Date.now(),
      currentVersion,
      update,
    };
    writeCachedResult(result, os);
    return result;
  } catch (err) {
    return {
      checkedAt: Date.now(),
      currentVersion,
      update: null,
      error: err instanceof Error ? err.message : String(err),
    };
  }
}

export async function openExternalUrl(url: string): Promise<void> {
  if (isTauri()) {
    try {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
      return;
    } catch {
      /* fallback below */
    }
  }
  window.open(url, "_blank", "noopener,noreferrer");
}
