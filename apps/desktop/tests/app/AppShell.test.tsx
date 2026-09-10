import { render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";
import AppShell from "../../src/app/AppShell";

vi.mock("../../src/app/AppProvider", () => ({
  useApp: () => ({ dark: false }),
}));
vi.mock("../../src/components/StorageStatus", () => ({ default: () => null }));
vi.mock("../../src/components/TitleBar", () => ({
  default: () => <header data-testid="title-bar">Title bar</header>,
}));

describe("AppShell layout", () => {
  it("owns the viewport while its TitleBar sibling fills the remaining space", () => {
    render(
      <MemoryRouter>
        <Routes>
          <Route element={<AppShell />}>
            <Route index element={<main>Page content</main>} />
          </Route>
        </Routes>
      </MemoryRouter>,
    );

    const shell = screen.getByTestId("title-bar").parentElement;
    const content = screen.getByText("Page content").parentElement;
    expect(shell?.className).toContain("h-screen");
    expect(content?.className).toContain("flex-1");
    expect(content?.className).toContain("min-h-0");
  });
});
