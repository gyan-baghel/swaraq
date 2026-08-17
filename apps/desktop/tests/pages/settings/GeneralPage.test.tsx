import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import GeneralPage from "../../../src/pages/settings/GeneralPage";

vi.mock("../../../src/app/AppProvider", () => ({
  useApp: () => ({
    appearance: "system",
    settings: { confirmDiscard: true },
    update: vi.fn(),
    updateAppearance: vi.fn(),
  }),
}));

vi.mock("../../../src/components/AutostartToggle", () => ({
  default: () => <div>Start at login</div>,
}));

describe("GeneralPage", () => {
  it("renders the remaining general preferences", () => {
    render(<GeneralPage />);
    expect(
      screen.getByRole("switch", { name: "Confirm discard" }),
    ).toBeTruthy();
  });
});
