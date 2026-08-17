import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { AppDialogProvider, useAppDialog } from "../../src/components/AppDialog";

afterEach(cleanup);

function Harness() {
  const dialog = useAppDialog();
  const [result, setResult] = useState("none");
  return (
    <>
      <button
        type="button"
        onClick={() =>
          void dialog
            .confirm({
              title: "Delete model?",
              message: "This cannot be undone.",
              tone: "danger",
            })
            .then((value) => setResult(String(value)))
        }
      >
        Open confirm
      </button>
      <button
        type="button"
        onClick={() =>
          void dialog
            .prompt({
              title: "Add phrase",
              inputLabel: "Phrase",
              initialValue: "Swaraq",
            })
            .then((value) => setResult(value ?? "cancelled"))
        }
      >
        Open prompt
      </button>
      <output>{result}</output>
    </>
  );
}

describe("AppDialog", () => {
  it("resolves confirmations from the reusable dialog", async () => {
    const user = userEvent.setup();
    render(
      <AppDialogProvider>
        <Harness />
      </AppDialogProvider>,
    );
    await user.click(screen.getByRole("button", { name: "Open confirm" }));
    expect(screen.getByRole("dialog")).toBeTruthy();
    const confirmButton = screen.getByRole("button", { name: "Confirm" });
    expect(confirmButton.querySelector("svg")).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Cancel" }).querySelector("svg"),
    ).toBeTruthy();
    await user.click(confirmButton);
    expect(await screen.findByText("true")).toBeTruthy();
  });

  it("returns prompt input on Enter and cancels with Escape", async () => {
    const user = userEvent.setup();
    render(
      <AppDialogProvider>
        <Harness />
      </AppDialogProvider>,
    );
    await user.click(screen.getByRole("button", { name: "Open prompt" }));
    const input = screen.getByRole("textbox", { name: "Phrase" });
    await user.clear(input);
    await user.type(input, "custom phrase{Enter}");
    expect(await screen.findByText("custom phrase")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Open prompt" }));
    await user.keyboard("{Escape}");
    expect(await screen.findByText("cancelled")).toBeTruthy();
  });
});
