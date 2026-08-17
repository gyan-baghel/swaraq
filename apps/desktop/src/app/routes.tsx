import { Navigate, Route, Routes } from "react-router-dom";
import AboutPage from "../pages/settings/AboutPage";
import AudioPage from "../pages/settings/AudioPage";
import DictationPage from "../pages/settings/DictationPage";
import GeneralPage from "../pages/settings/GeneralPage";
import HistoryPage from "../pages/HistoryPage";
import HomePage from "../pages/HomePage";
import PrivacyPage from "../pages/settings/PrivacyPage";
import SettingsLayout from "../pages/settings/SettingsLayout";
import TranscriptionPage from "../pages/settings/TranscriptionPage";
import AppShell from "./AppShell";

export default function AppRoutes() {
  return (
    <Routes>
      <Route element={<AppShell />}>
        <Route index element={<HomePage />} />
        <Route path="history" element={<HistoryPage />} />
        <Route path="settings" element={<SettingsLayout />}>
          <Route index element={<Navigate to="general" replace />} />
          <Route path="general" element={<GeneralPage />} />
          <Route path="audio" element={<AudioPage />} />
          <Route path="transcription" element={<TranscriptionPage />} />
          <Route path="dictation" element={<DictationPage />} />
          <Route path="privacy" element={<PrivacyPage />} />
          <Route path="about" element={<AboutPage />} />
        </Route>
        <Route path="*" element={<Navigate to="/" replace />} />
      </Route>
    </Routes>
  );
}
