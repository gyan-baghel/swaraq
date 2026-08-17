import { render, screen } from "@testing-library/react";
import { MemoryRouter, Outlet } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import AppRoutes from "../../src/app/routes";

vi.mock("../../src/app/AppShell", () => ({
  default: () => (
    <div data-testid="shell">
      <Outlet />
    </div>
  ),
}));
vi.mock("../../src/pages/HomePage", () => ({ default: () => <h1>Home route</h1> }));
vi.mock("../../src/pages/HistoryPage", () => ({ default: () => <h1>History route</h1> }));
vi.mock("../../src/pages/settings/SettingsLayout", () => ({
  default: () => (
    <div>
      <h1>Settings route</h1>
      <Outlet />
    </div>
  ),
}));
vi.mock("../../src/pages/settings/GeneralPage", () => ({
  default: () => <h2>General route</h2>,
}));
vi.mock("../../src/pages/settings/AudioPage", () => ({
  default: () => <h2>Audio route</h2>,
}));
vi.mock("../../src/pages/settings/TranscriptionPage", () => ({
  default: () => <h2>Transcription route</h2>,
}));
vi.mock("../../src/pages/settings/DictationPage", () => ({
  default: () => <h2>Dictation route</h2>,
}));
vi.mock("../../src/pages/settings/PrivacyPage", () => ({
  default: () => <h2>Privacy route</h2>,
}));
vi.mock("../../src/pages/settings/AboutPage", () => ({
  default: () => <h2>About route</h2>,
}));

describe("application routes", () => {
  beforeEach(() => (window.location.hash = ""));

  it("renders the home page at the index route", () => {
    render(
      <MemoryRouter initialEntries={["/"]}>
        <AppRoutes />
      </MemoryRouter>,
    );
    expect(screen.getByRole("heading", { name: "Home route" })).toBeTruthy();
  });

  it("renders the history page at its own top-level route", () => {
    render(
      <MemoryRouter initialEntries={["/history"]}>
        <AppRoutes />
      </MemoryRouter>,
    );
    expect(screen.getByRole("heading", { name: "History route" })).toBeTruthy();
  });

  it("redirects the Settings index to General", async () => {
    render(
      <MemoryRouter initialEntries={["/settings"]}>
        <AppRoutes />
      </MemoryRouter>,
    );
    expect(
      await screen.findByRole("heading", { name: "General route" }),
    ).toBeTruthy();
  });

  it.each([
    ["audio", "Audio route"],
    ["transcription", "Transcription route"],
    ["dictation", "Dictation route"],
    ["privacy", "Privacy route"],
    ["about", "About route"],
  ])("renders the %s Settings outlet", (path, heading) => {
    render(
      <MemoryRouter initialEntries={[`/settings/${path}`]}>
        <AppRoutes />
      </MemoryRouter>,
    );
    expect(screen.getByRole("heading", { name: heading })).toBeTruthy();
  });
});
