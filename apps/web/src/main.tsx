import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createBrowserRouter, RouterProvider } from "react-router-dom";
import { Toaster } from "sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { applyTheme, initialTheme, useDark } from "@/lib/theme";
import { App } from "./App";
import { CrashPage } from "./pages/CrashPage";
import "./styles/app.css";

const root = document.getElementById("root");
if (!root) throw new Error("找不到應用程式根節點");

// Apply the saved theme before the first paint so dark mode does not flash.
applyTheme(initialTheme());

const router = createBrowserRouter(
  [{ path: "*", element: <App />, errorElement: <CrashPage /> }],
  { basename: import.meta.env.BASE_URL },
);

/** At the top: the bottom edge belongs to the assistant's input box and the exam's submit bar. */
function Notices() {
  return (
    <Toaster
      position="top-center"
      offset={56}
      mobileOffset={56}
      theme={useDark() ? "dark" : "light"}
      containerAriaLabel="通知"
      toastOptions={{ className: "!font-sans" }}
    />
  );
}

createRoot(root).render(
  <StrictMode>
    <TooltipProvider delay={300}>
      <RouterProvider router={router} />
    </TooltipProvider>
    <Notices />
  </StrictMode>,
);
