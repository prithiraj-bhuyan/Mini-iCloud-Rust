import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Editor } from "../src/components/Editor";
import { ApiError } from "../src/lib/api";
it("keeps the draft and original precondition after a stale save", async () => {
  const save = vi.fn().mockRejectedValue(new ApiError("stale", 412));
  render(
    <Editor
      document={{
        path: "notes.txt",
        text: "original",
        expected: [{ replica: 1, seq: 1 }],
        bom: false,
        crlf: false,
      }}
      currentHeads={[{ replica: 2, seq: 3 }]}
      maxBytes={1048576}
      onClose={vi.fn()}
      onSave={save}
      onReload={vi.fn()}
    />,
  );
  fireEvent.change(screen.getByRole("textbox", { name: "Document contents" }), {
    target: { value: "my draft" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
  await waitFor(() =>
    expect(screen.getByRole("alert")).toHaveTextContent("Your draft is safe"),
  );
  expect(
    screen.getByRole("textbox", { name: "Document contents" }),
  ).toHaveValue("my draft");
  expect(save.mock.calls[0][2]).toEqual([{ replica: 1, seq: 1 }]);
});
it("asks before discarding unsaved edits", () => {
  const close = vi.fn();
  render(
    <Editor
      document={{
        path: "notes.txt",
        text: "before",
        expected: [],
        bom: false,
        crlf: false,
      }}
      currentHeads={[]}
      maxBytes={1048576}
      onClose={close}
      onSave={vi.fn()}
      onReload={vi.fn()}
    />,
  );
  fireEvent.change(screen.getByRole("textbox", { name: "Document contents" }), {
    target: { value: "after" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Close dialog" }));
  expect(screen.getByText("Discard this draft?")).toBeInTheDocument();
  expect(close).not.toHaveBeenCalled();
});
