import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MotionConfig } from "motion/react";
import "@astryxdesign/core/reset.css";
import "@astryxdesign/core/astryx.css";
import "@astryxdesign/core/theme.css";
import "../vendor/motion-ui/foundation.css";
import { followAppearance } from "./ui/appearance";
import App from "./App";

const stopFollowing = followAppearance();
if (import.meta.hot) import.meta.hot.dispose(stopFollowing);
const client = new QueryClient({
  defaultOptions: { queries: { refetchOnWindowFocus: false } },
});
createRoot(document.getElementById("root")!).render(
  <MotionConfig reducedMotion="user">
    <QueryClientProvider client={client}>
      <App />
    </QueryClientProvider>
  </MotionConfig>,
);
