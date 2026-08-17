import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { Select, SelectItem } from "../../src/components/ui/select";

// jsdom has no layout, so the menu's scroll-into-view call needs a stub.
beforeAll(() => {
  Element.prototype.scrollIntoView = vi.fn();
});
afterEach(cleanup);

function renderSelect(onValueChange = vi.fn(), value = "type") {
  render(
    <Select
      label="Insert method"
      value={value}
      onValueChange={onValueChange}
    >
      <SelectItem value="type">Type</SelectItem>
      <SelectItem value="paste">Paste</SelectItem>
      <SelectItem value="none" disabled>
        Unavailable
      </SelectItem>
    </Select>,
  );
  return { trigger: screen.getByRole("combobox", { name: "Insert method" }) };
}

describe("Select", () => {
  it("shows the selected option on the trigger and stays closed until asked", () => {
    const { trigger } = renderSelect();
    expect(trigger.textContent).toContain("Type");
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  it("opens on click and marks the current value as selected", async () => {
    const user = userEvent.setup();
    const { trigger } = renderSelect();

    await user.click(trigger);
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    const options = screen.getAllByRole("option");
    expect(options.map((option) => option.textContent)).toEqual([
      "Type",
      "Paste",
      "Unavailable",
    ]);
    expect(options[0].getAttribute("aria-selected")).toBe("true");
    expect(options[1].getAttribute("aria-selected")).toBe("false");
  });

  it("reports the chosen value when an option is clicked", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    const { trigger } = renderSelect(onValueChange);

    await user.click(trigger);
    await user.click(screen.getByRole("option", { name: "Paste" }));

    expect(onValueChange).toHaveBeenCalledExactlyOnceWith("paste");
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  it("is operable from the keyboard alone", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    const { trigger } = renderSelect(onValueChange);

    trigger.focus();
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("listbox")).toBeTruthy();

    await user.keyboard("{ArrowDown}{Enter}");
    expect(onValueChange).toHaveBeenCalledExactlyOnceWith("paste");
  });

  it("skips disabled options when arrowing past them", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    const { trigger } = renderSelect(onValueChange);

    trigger.focus();
    // Down twice would land on the disabled third option; it must hold at Paste.
    await user.keyboard("{ArrowDown}{ArrowDown}{ArrowDown}{Enter}");
    expect(onValueChange).toHaveBeenCalledExactlyOnceWith("paste");
  });

  it("closes on Escape without reporting a change", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    const { trigger } = renderSelect(onValueChange);

    await user.click(trigger);
    await user.keyboard("{Escape}");

    expect(screen.queryByRole("listbox")).toBeNull();
    expect(onValueChange).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(trigger);
  });

  it("jumps to an option by typing its first letters", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    const { trigger } = renderSelect(onValueChange);

    await user.click(trigger);
    await user.keyboard("pa{Enter}");

    expect(onValueChange).toHaveBeenCalledExactlyOnceWith("paste");
  });
});
