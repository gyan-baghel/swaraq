import { AppProvider } from "./app/AppProvider";
import AppRoutes from "./app/routes";

export default function App() {
  return (
    <AppProvider>
      <AppRoutes />
    </AppProvider>
  );
}
