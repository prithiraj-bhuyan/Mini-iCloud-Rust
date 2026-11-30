import { describe, it, expect } from "vitest";
import { decodeWire, encodeWire } from "../src/lib/api";
import {
  decodeText,
  encodeText,
  headsKey,
  validatePath,
  conflicted,
  deleted,
  foldersWithin,
} from "../src/lib/files";
import { planUploads } from "../src/lib/uploads";
import type { CloudFile } from "../src/types";
const file: CloudFile = {
  path: "notes/hello.txt",
  versions: [
    {
      id: { replica: 1, seq: 2 },
      path: "notes/hello.txt",
      blob_id: "a".repeat(64),
      is_deleted: false,
      context: [],
    },
  ],
};
describe("wire and file safeguards", () => {
  it("round trips full u64 sequences without rounding", () => {
    const input = '{"replica":1,"seq":18446744073709551615}';
    expect(encodeWire(decodeWire(input))).toBe(input);
  });
  it("compares complete head sets independent of order", () =>
    expect(
      headsKey([
        { replica: 1, seq: 8 },
        { replica: 2, seq: 9n },
      ]),
    ).toBe(
      headsKey([
        { replica: 2, seq: 9 },
        { replica: 1, seq: 8n },
      ]),
    ));
  it.each([
    "../bad",
    "/bad",
    "a//b",
    "a/./b",
    "a\\b",
    ".MINI-ICLOUD/file",
    "a:b",
    "a\u0000b",
  ])("rejects unsafe path %s", (path) =>
    expect(validatePath(path)).not.toBeNull(),
  );
  it("accepts normal nested Unicode paths", () =>
    expect(validatePath("notes/café.md")).toBeNull());
  it("preserves BOM and CRLF on a text round trip", () => {
    const bytes = encodeText("hello\nworld", true, true);
    const t = decodeText(bytes, "hello.txt")!;
    expect(t).toEqual({ text: "hello\nworld", bom: true, crlf: true });
    expect(encodeText(t.text, t.bom, t.crlf)).toEqual(bytes);
  });
  it("rejects invalid UTF-8", () =>
    expect(decodeText([255, 254], "hello.txt")).toBeNull());
  it("distinguishes concurrent deletions from live conflicts", () => {
    const f = {
      ...file,
      versions: [
        file.versions[0],
        { ...file.versions[0], id: { replica: 2, seq: 1 } },
      ],
    };
    expect(conflicted(f)).toBe(true);
    const r = {
      ...f,
      versions: f.versions.map((v) => ({ ...v, is_deleted: true })),
    };
    expect(deleted(r)).toBe(true);
    expect(conflicted(r)).toBe(false);
  });
  it("derives folders from actual paths", () =>
    expect(foldersWithin([file], "")).toEqual([
      { name: "notes", path: "notes/", count: 1, conflicts: 0 },
    ]));
  it("captures upload preconditions before writes", () => {
    const plan = planUploads(
      [{ file: new File(["hi"], "hello.txt"), path: "hello.txt" }],
      [file],
      "notes/",
      1048576,
    );
    expect(plan[0].expected).toEqual([{ replica: 1, seq: 2 }]);
    file.versions[0].id.seq = 3;
    expect(plan[0].expected[0].seq).toBe(2);
  });
  it("rejects duplicate and oversized uploads", () => {
    const a = { file: new File(["large"], "a.txt"), path: "a.txt" };
    expect(planUploads([a, a], [], "", 1).every((p) => p.error)).toBe(true);
  });
});
