import type { CloudFile, RevisionId } from "../types";
import { headsOf, conflicted, validatePath } from "./files";

export interface UploadFile {
  file: File;
  path: string;
}
export interface UploadPlan extends UploadFile {
  expected: RevisionId[];
  replacing: boolean;
  error?: string;
}
export function planUploads(
  input: UploadFile[],
  catalog: CloudFile[],
  prefix: string,
  maxBytes: number,
): UploadPlan[] {
  const existing = new Map(catalog.map((file) => [file.path, file]));
  const seen = new Set<string>();
  return input.map((item) => {
    const path = prefix + item.path;
    const current = existing.get(path);
    const error =
      validatePath(path) ||
      (seen.has(path) ? "Duplicate path in this upload." : null) ||
      (item.file.size > maxBytes
        ? "Larger than the current file limit."
        : null) ||
      (current && conflicted(current)
        ? "Resolve the existing conflict first."
        : null);
    seen.add(path);
    return {
      ...item,
      path,
      expected: headsOf(current),
      replacing: !!current && current.versions.some((v) => !v.is_deleted),
      error: error || undefined,
    };
  });
}
interface Entry {
  isFile: boolean;
  isDirectory: boolean;
  name: string;
  file?: (
    done: (file: File) => void,
    fail: (error: DOMException) => void,
  ) => void;
  createReader?: () => {
    readEntries: (
      done: (entries: Entry[]) => void,
      fail: (error: DOMException) => void,
    ) => void;
  };
}
export async function droppedFiles(
  items: DataTransferItemList,
  fallback: FileList,
): Promise<UploadFile[]> {
  const output: UploadFile[] = [];
  async function walk(entry: Entry, prefix = ""): Promise<void> {
    if (output.length >= 1000)
      throw new Error("Upload at most 1,000 files at a time.");
    if (entry.isFile && entry.file) {
      const file = await new Promise<File>((resolve, reject) =>
        entry.file!(resolve, reject),
      );
      output.push({ file, path: prefix + file.name });
    } else if (entry.isDirectory && entry.createReader) {
      const reader = entry.createReader();
      while (true) {
        const children = await new Promise<Entry[]>((resolve, reject) =>
          reader.readEntries(resolve, reject),
        );
        if (!children.length) break;
        for (const child of children)
          await walk(child, `${prefix}${entry.name}/`);
      }
    }
  }
  const entries: Entry[] = [];
  for (const item of Array.from(items)) {
    const entry = (
      item as DataTransferItem & { webkitGetAsEntry?: () => Entry | null }
    ).webkitGetAsEntry?.();
    if (entry) entries.push(entry);
  }
  if (entries.length) {
    for (const entry of entries) await walk(entry);
  } else
    for (const file of Array.from(fallback))
      output.push({ file, path: file.name });
  return output;
}
