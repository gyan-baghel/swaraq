import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../src/components/AppDialog";
import SettingsLayout from "../../../src/pages/settings/SettingsLayout";

const { reset } = vi.hoisted(() => ({ reset: vi.fn() }));

vi.mock("../../../src/app/AppProvider", () => ({
  useApp: () => ({ ready: true, reset }),
}));

describe("SettingsLayout layout", () => {
  it("keeps status and reset in the sidebar without a footer or Done button", async () => {
    const user = userEvent.setup();
    const { container } = render(
      <AppDialogProvider>
        <MemoryRouter initialEntries={["/settings/general"]}>
          <Routes>
            <Route path="settings" element={<SettingsLayout />}>
              <Route
                path="general"
                element={<div>General settings content</div>}
              />
            </Route>
          </Routes>
        </MemoryRouter>
      </AppDialogProvider>,
    );

    const sidebar = container.querySelector("aside");
    expect(sidebar).toBeTruthy();
    expect(container.querySelector("header")).toBeNull();
    expect(
      screen.getByRole("heading", { name: "Settings" }).closest("aside"),
    ).toBe(sidebar);
    expect(
      screen
        .getByRole("button", { name: "Reset to defaults" })
        .closest("aside"),
    ).toBe(sidebar);
    // Settings apply instantly and each control shows its own state, so the
    // sidebar carries no standing "saved" claim.
    expect(screen.queryByText("Preferences saved")).toBeNull();
    expect(screen.queryByRole("status")).toBeNull();
    expect(screen.queryByText("Make Swaraq work your way.")).toBeNull();
    expect(screen.getByText("General settings content")).toBeTruthy();
    expect(container.querySelector("footer")).toBeNull();
    expect(screen.queryByRole("button", { name: "Done" })).toBeNull();

    const backButton = screen.getByRole("button", { name: "Back" });
    expect(backButton.querySelector("svg")).toBeTruthy();
    for (const label of [
      "General",
      "Audio",
      "Transcription",
      "Dictation",
      "Privacy & data",
      "About",
    ]) {
      const link = screen.getByRole("link", { name: label });
      expect(link.textContent).toContain(label);
      expect(link.querySelector("svg")).toBeTruthy();
    }

    await user.click(screen.getByRole("button", { name: "Reset to defaults" }));
    await user.click(screen.getByRole("button", { name: "Reset settings" }));
    expect(reset).toHaveBeenCalledOnce();
  });
});
