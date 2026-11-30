import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import App from "../src/App";
import { decodeWire, encodeWire } from "../src/lib/api";
import type { CloudFile } from "../src/types";
afterEach(() => vi.unstubAllGlobals());
it("tracks the chosen name after a new document is saved", async () => {
  const files: CloudFile[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (_url, init) => {
      const r = decodeWire(init.body) as any;
      let result: unknown;
      if (r.action === "catalog") result = { kind: "files", files };
      if (r.action === "info")
        result = {
          kind: "info",
          info: {
            replica: 1,
            max_file_bytes: 1048576,
            sync_enabled: false,
            folder_linked: false,
          },
        };
      if (r.action === "summary") result = { kind: "summary", known: [] };
      if (r.action === "sync_status")
        result = { kind: "sync_status", status: null };
      if (r.action === "write") {
        const revision = {
          id: { replica: 1, seq: 1 },
          path: r.path,
          blob_id: "a".repeat(64),
          is_deleted: false,
          context: [],
        };
        files.push({ path: r.path, versions: [revision] });
        result = { kind: "committed", revision };
      }
      return new Response(encodeWire(result), { status: 200 });
    }),
  );
  render(<App />);
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "New document" })).toBeEnabled(),
  );
  fireEvent.click(screen.getByRole("button", { name: "New document" }));
  fireEvent.change(screen.getByRole("textbox", { name: "File name" }), {
    target: { value: "chosen.md" },
  });
  fireEvent.change(screen.getByRole("textbox", { name: "Document contents" }), {
    target: { value: "my draft" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
  await waitFor(() =>
    expect(
      within(screen.getByRole("dialog")).getByText("Saved", { exact: true }),
    ).toBeInTheDocument(),
  );
  expect(
    screen.queryByText(/This file has changed since/),
  ).not.toBeInTheDocument();
});
