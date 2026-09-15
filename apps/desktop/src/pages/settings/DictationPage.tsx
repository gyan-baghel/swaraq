import { Eye, Keyboard, TextCursorInput } from "lucide-react";
import { useEffect, useState } from "react";
import { liveCapability } from "../../services/dictation";
import { useApp } from "../../app/AppProvider";
import InputAccessPanel from "../../components/InputAccessPanel";
import {
  Control,
  Kbd,
  SettingsGroup,
  SettingsNote,
  SettingsSection,
  Toggle,
} from "../../components/SettingsControls";
import { Select, SelectItem } from "../../components/ui/select";
import {
  insertionCapabilities,
  type Capabilities,
} from "../../services/insertion";
import { HOLD_KEY_LABELS, type AppSettings } from "../../types";

export default function DictationPage() {
  const { settings, update, models } = useApp();
  const [live, setLive] = useState({
    available: false,
    reason: "Checking live delivery support…",
  });
  useEffect(() => {
    let disposed = false;
    let sequence = 0;
    const refresh = () => {
      const request = ++sequence;
      void liveCapability()
        .then((value) => {
          if (!disposed && request === sequence) setLive(value);
        })
        .catch(() => {
          if (!disposed && request === sequence) {
            setLive({
              available: false,
              reason: "Could not check live delivery support",
            });
          }
        });
    };
    refresh();
    window.addEventListener("focus", refresh);
    return () => {
      disposed = true;
      window.removeEventListener("focus", refresh);
    };
  }, [settings.model, settings.insertMethod, models]);
  const [capabilities, setCapabilities] = useState<Capabilities | null>(null);
  useEffect(() => {
    void insertionCapabilities()
      .then(setCapabilities)
      .catch(() => setCapabilities(null));
  }, []);
  return (
    <SettingsSection
      title="Dictation"
      description="The hold-to-talk key works in any application, whether or not this window is open."
    >
      <div className="flex items-center gap-3 rounded-[10px] border border-line bg-surface px-4 py-3.5 text-sm text-ink">
        <Keyboard aria-hidden="true" className="size-4 shrink-0 text-subtle" />
        <p>
          Hold <Kbd>{HOLD_KEY_LABELS[settings.holdKey]}</Kbd>, speak, then
          release.
        </p>
      </div>

      <SettingsGroup label="Delivery timing">
        <Control
          icon={TextCursorInput}
          label="Insert finalized phrases while speaking"
          description={
            live.available
              ? "Text is typed into whichever application currently has focus after a speech pause. Switching applications changes the receiving target."
              : live.reason
          }
        >
          <fieldset
            disabled={
              !live.available && settings.deliveryMode !== "live-phrases"
            }
          >
            <Toggle
              checked={settings.deliveryMode === "live-phrases"}
              onChange={(enabled) =>
                update({
                  deliveryMode: enabled ? "live-phrases" : "final-on-stop",
                })
              }
              label="Live phrase insertion"
            />
          </fieldset>
        </Control>
      </SettingsGroup>
      <SettingsGroup label="Hold to talk">
        <Control
          icon={Keyboard}
          label="Hold-to-talk key"
          description="Pick a key you do not otherwise use — Swaraq watches it globally."
        >
          <Select
            label="Hold-to-talk key"
            value={settings.holdKey}
            onValueChange={(value) =>
              update({ holdKey: value as AppSettings["holdKey"] })
            }
          >
            <SelectItem value="right-ctrl">Right Ctrl</SelectItem>
            <SelectItem value="right-alt">Right Alt</SelectItem>
            <SelectItem value="caps-lock">Caps Lock</SelectItem>
          </Select>
        </Control>
        <Control
          icon={Eye}
          label="Show panel while dictating"
          description="A small always-on-top panel showing the level meter and what has been heard so far."
        >
          <Toggle
            checked={settings.showHud}
            onChange={(showHud) => update({ showHud })}
            label="Show panel while dictating"
          />
        </Control>
      </SettingsGroup>

      {capabilities?.honoursInsertMethod !== false && (
        <SettingsGroup label="Insertion">
          <Control
            icon={TextCursorInput}
            label="Insert method"
            description="Typing leaves your clipboard alone. Pasting is faster for long dictations but replaces the clipboard contents."
          >
            <Select
              label="Insert method"
              value={settings.insertMethod}
              onValueChange={(value) =>
                update({ insertMethod: value as AppSettings["insertMethod"] })
              }
            >
              <SelectItem value="type">Type (keeps clipboard)</SelectItem>
              <SelectItem value="paste">
                Paste (faster, uses clipboard)
              </SelectItem>
            </Select>
          </Control>
        </SettingsGroup>
      )}

      <InputAccessPanel />

      <SettingsNote>
        Closing the window keeps Swaraq running in the tray, so the hold key
        stays live. Quit from the tray menu.
      </SettingsNote>
    </SettingsSection>
  );
}
