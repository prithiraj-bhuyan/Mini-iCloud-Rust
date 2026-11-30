import type { CloudFile, RevisionId, Revision, Sequence } from "../types";

export const idKey = (id: RevisionId) => `${id.replica}:${String(id.seq)}`;
export const headsKey = (ids: RevisionId[]) => ids.map(idKey).sort().join("|");
export const headsOf = (file?: CloudFile) =>
  (file?.versions || []).map((v) => ({ ...v.id }));
export const deleted = (file: CloudFile) =>
  file.versions.length > 0 && file.versions.every((v) => v.is_deleted);
export const conflicted = (file: CloudFile) =>
  file.versions.length > 1 && !deleted(file);
export const basename = (path: string) => path.split("/").at(-1) || path;
export const parentPath = (path: string) =>
  path.includes("/") ? path.slice(0, path.lastIndexOf("/") + 1) : "";
export const extension = (path: string) =>
  basename(path).includes(".")
    ? basename(path).split(".").at(-1)!.toLowerCase()
    : "";
export const formatBytes = (bytes: number) =>
  bytes < 1024
    ? `${bytes} B`
    : bytes < 1048576
      ? `${(bytes / 1024).toFixed(1).replace(/\.0$/, "")} KB`
      : `${(bytes / 1048576).toFixed(1).replace(/\.0$/, "")} MB`;
export function versionLabel(id: RevisionId) {
  return `Device ${id.replica} · v${String(id.seq)}`;
}
export function compareSequence(a: Sequence, b: Sequence) {
  return BigInt(a) < BigInt(b) ? -1 : BigInt(a) > BigInt(b) ? 1 : 0;
}
export function fileKind(
  path: string,
): "image" | "code" | "document" | "archive" | "file" {
  const ext = extension(path);
  if (["png", "jpg", "jpeg", "gif", "webp", "avif"].includes(ext))
    return "image";
  if (
    [
      "rs",
      "js",
      "jsx",
      "ts",
      "tsx",
      "json",
      "toml",
      "yaml",
      "yml",
      "css",
      "html",
      "py",
      "sh",
      "sql",
      "xml",
      "svg",
    ].includes(ext)
  )
    return "code";
  if (
    [
      "md",
      "markdown",
      "txt",
      "csv",
      "log",
      "pdf",
      "doc",
      "docx",
      "rtf",
    ].includes(ext)
  )
    return "document";
  if (["zip", "gz", "tar", "7z", "rar"].includes(ext)) return "archive";
  return "file";
}
export const kindLabel = (path: string) => {
  const ext = extension(path);
  if (ext === "md") return "Markdown";
  if (ext === "txt") return "Text document";
  if (ext) return `${ext.toUpperCase()} file`;
  return "File";
};
export function validatePath(path: string): string | null {
  if (!path || !path.trim()) return "Enter a file name.";
  if (path.split("/").some((p) => !p || p === "." || p === ".."))
    return "Use a relative file path with named folders.";
  if (/[\\:\x00-\x1f\x7f]/.test(path))
    return "This name contains an unsupported character.";
  if (path.split("/")[0].toLowerCase() === ".mini-icloud")
    return "The .mini-icloud folder is reserved.";
  return null;
}
export function decodeText(
  contents: number[],
  path: string,
): { text: string; bom: boolean; crlf: boolean } | null {
  if (
    ["image", "archive"].includes(fileKind(path)) ||
    [
      "pdf",
      "doc",
      "docx",
      "rtf",
      "mp3",
      "mp4",
      "mov",
      "wasm",
      "woff",
      "woff2",
    ].includes(extension(path))
  )
    return null;
  try {
    const bytes = new Uint8Array(contents);
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    if (/[\x00-\x08\x0b\x0c\x0e-\x1f]/.test(text)) return null;
    return {
      text: text.replace(/\r\n/g, "\n"),
      bom: bytes[0] === 239 && bytes[1] === 187 && bytes[2] === 191,
      crlf: text.includes("\r\n"),
    };
  } catch {
    return null;
  }
}
export function encodeText(text: string, bom = false, crlf = false) {
  const content =
    (bom ? "\ufeff" : "") + (crlf ? text.replace(/\r?\n/g, "\r\n") : text);
  return Array.from(new TextEncoder().encode(content));
}
export function blobFor(contents: number[], path: string) {
  const types: Record<string, string> = {
    png: "image/png",
    jpg: "image/jpeg",
    jpeg: "image/jpeg",
    gif: "image/gif",
    webp: "image/webp",
    avif: "image/avif",
    pdf: "application/pdf",
  };
  return new Blob([new Uint8Array(contents).buffer], {
    type: types[extension(path)] || "application/octet-stream",
  });
}
export function download(contents: number[], path: string) {
  const url = URL.createObjectURL(blobFor(contents, path));
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = basename(path);
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
export function foldersWithin(files: CloudFile[], prefix: string) {
  const folders = new Map<
    string,
    { name: string; path: string; count: number; conflicts: number }
  >();
  for (const file of files) {
    if (deleted(file) || !file.path.startsWith(prefix)) continue;
    const rest = file.path.slice(prefix.length);
    if (!rest.includes("/")) continue;
    const name = rest.split("/")[0],
      path = `${prefix}${name}/`;
    const folder = folders.get(path) || { name, path, count: 0, conflicts: 0 };
    folder.count++;
    if (conflicted(file)) folder.conflicts++;
    folders.set(path, folder);
  }
  return [...folders.values()].sort((a, b) => a.name.localeCompare(b.name));
}
export function latest(file: CloudFile): Revision {
  return [...file.versions].sort(
    (a, b) =>
      compareSequence(b.id.seq, a.id.seq) || a.id.replica - b.id.replica,
  )[0];
}
export function relativeTime(time: number) {
  const seconds = Math.max(0, Math.floor((Date.now() - time) / 1000));
  return seconds < 10
    ? "Just now"
    : seconds < 60
      ? `${seconds}s ago`
      : seconds < 3600
        ? `${Math.floor(seconds / 60)}m ago`
        : `${Math.floor(seconds / 3600)}h ago`;
}
