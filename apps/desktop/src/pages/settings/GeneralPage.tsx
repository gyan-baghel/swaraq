import { Shield } from "lucide-react";
import { useApp } from "../../app/AppProvider";
import AutostartToggle from "../../components/AutostartToggle";
import {
  AppearanceCard,
  Control,
  SettingsGroup,
  SettingsSection,
  Toggle,
} from "../../components/SettingsControls";

export default function GeneralPage() {
  const { appearance, settings, update, updateAppearance } = useApp();
  return (
    <SettingsSection
      title="General"
      description="How Swaraq looks, and how it behaves when your computer starts."
    >
      <div>
        <h3
          id="appearance-label"
          className="mb-2 px-1 text-xs font-semibold tracking-wide text-subtle uppercase"
        >
          Appearance
        </h3>
        <div
          className="grid grid-cols-3 gap-2"
          role="radiogroup"
          aria-labelledby="appearance-label"
        >
          <AppearanceCard
            label="Light"
            mode="light"
            selected={appearance === "light"}
            onSelect={() => updateAppearance("light")}
          />
          <AppearanceCard
            label="Dark"
            mode="dark"
            selected={appearance === "dark"}
            onSelect={() => updateAppearance("dark")}
          />
          <AppearanceCard
            label="System"
            mode="system"
            selected={appearance === "system"}
            onSelect={() => updateAppearance("system")}
          />
        </div>
      </div>

      <SettingsGroup label="Behaviour">
        <Control
          icon={Shield}
          label="Confirm discard"
          description="Ask before throwing away a transcript that has not been inserted."
        >
          <Toggle
            checked={settings.confirmDiscard}
            onChange={(confirmDiscard) => update({ confirmDiscard })}
            label="Confirm discard"
          />
        </Control>
        <AutostartToggle />
      </SettingsGroup>
    </SettingsSection>
  );
}
