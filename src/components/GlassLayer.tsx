import { Glass } from "glisse";
import { useLiquidGlass } from "../lib/liquidGlass";

/**
 * Glisse's Liquid Glass as the backing material of a surface: it frosts, lights
 * and, on small surfaces, bends what is behind it. It is mounted only for the
 * Liquid Glass theme, so the other themes pay nothing for it.
 */
export function GlassLayer() {
  return useLiquidGlass() ? <Glass className="glass-layer" aria-hidden="true" /> : null;
}
