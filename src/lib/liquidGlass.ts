import { createContext, useContext } from "react";

/** True while the Liquid Glass theme is active. Provided by App. */
export const LiquidGlassContext = createContext(false);

export const useLiquidGlass = (): boolean => useContext(LiquidGlassContext);
