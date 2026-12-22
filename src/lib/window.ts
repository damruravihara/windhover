import { getCurrentWindow } from "@tauri-apps/api/window";
import { isDesktop } from "./api";

export async function performWindowAction(
  action: "minimize" | "toggleMaximize" | "close",
): Promise<boolean> {
  if (!isDesktop) {
    return false;
  }
  const appWindow = getCurrentWindow();
  if (action === "minimize") {
    await appWindow.minimize();
  } else if (action === "toggleMaximize") {
    await appWindow.toggleMaximize();
  } else {
    await appWindow.close();
  }
  return true;
}

