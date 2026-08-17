import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Mic, RefreshCw } from "lucide-react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Control, SettingsButton, Toggle } from "../../src/components/SettingsControls";

afterEach(cleanup);

describe("Settings controls", () => {
  it("shows the setting title beside its icon and control", () => {
    render(
      <Control icon={Mic} label="Microphone">
        <span>System default</span>
      </Control>,
    );

    const title = screen.getByText("Microphone");
    expect(title).toBeTruthy();
    expect(title.closest("div")?.querySelector("svg")).toBeTruthy();
    expect(screen.getByText("System default")).toBeTruthy();
  });

  it("renders action buttons with an icon and visible label", async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    render(
      <SettingsButton icon={RefreshCw} label="Refresh" onClick={onClick} />,
    );

    const button = screen.getByRole("button", { name: "Refresh" });
    expect(button.textContent).toContain("Refresh");
    expect(button.querySelector("svg")).toBeTruthy();
    await user.click(button);
    expect(onClick).toHaveBeenCalledOnce();
  });

  it("keeps switches accessible through the visible setting title", () => {
    render(
      <Control icon={Mic} label="Microphone access">
        <Toggle checked onChange={vi.fn()} label="Microphone access" />
      </Control>,
    );

    expect(screen.getByText("Microphone access")).toBeTruthy();
    expect(
      screen.getByRole("switch", { name: "Microphone access" }),
    ).toBeTruthy();
  });
});
