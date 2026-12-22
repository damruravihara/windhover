import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type RefCallback,
} from "react";

function placeIndicator(
  container: HTMLElement,
  indicator: HTMLElement,
  target: HTMLElement,
) {
  const containerRect = container.getBoundingClientRect();
  const targetRect = target.getBoundingClientRect();
  // The indicator is absolutely positioned in the container's padding box.
  indicator.style.left = `${
    targetRect.left - containerRect.left - container.clientLeft + container.scrollLeft
  }px`;
  indicator.style.top = `${
    targetRect.top - containerRect.top - container.clientTop + container.scrollTop
  }px`;
  indicator.style.width = `${targetRect.width}px`;
  indicator.style.height = `${targetRect.height}px`;
}

/**
 * Drives a single .liquid-tab-indicator inside a tab group.
 *
 * The indicator is a real DOM element positioned behind the active tab. On a
 * tab change it travels from its current visual position to the new tab while
 * stretching along the travel axis, compressing on arrival and settling with a small
 * elastic overshoot. Using the Web Animations API keeps every frame on the
 * compositor (translate + scale only) and lets a fast second click start from
 * the indicator's actual in-flight position rather than jumping.
 */
export function useLiquidTabs<T extends HTMLElement = HTMLDivElement>(
  activeKey: string | number,
  targetSelector: string,
  axis: "x" | "y" = "x",
): RefCallback<T> {
  const [container, setContainer] = useState<T | null>(null);
  const animationRef = useRef<Animation | null>(null);
  const positionedRef = useRef(false);

  useLayoutEffect(() => {
    if (!container) {
      animationRef.current?.cancel();
      animationRef.current = null;
      positionedRef.current = false;
      return;
    }

    const indicator = container.querySelector<HTMLElement>(".liquid-tab-indicator");
    const target = container.querySelector<HTMLElement>(targetSelector);
    if (!indicator) return;
    if (!target) {
      delete indicator.dataset.liquidReady;
      positionedRef.current = false;
      return;
    }

    // Capture where the indicator is visually right now. A previous liquid
    // animation may still be in flight when another tab is pressed.
    const previousRect = indicator.getBoundingClientRect();
    const wasPositioned =
      positionedRef.current && indicator.dataset.liquidReady === "true";
    animationRef.current?.cancel();
    animationRef.current = null;

    placeIndicator(container, indicator, target);
    indicator.dataset.liquidReady = "true";
    positionedRef.current = true;

    // Keep the indicator attached if the group or its labels change size
    // (responsive resize, font swap, zoom). This is set up before any early
    // return so a first placement or reduced motion is covered too. Initial
    // ResizeObserver callbacks report unchanged sizes and are ignored so they
    // cannot kill the intro animation.
    const measure = (element: HTMLElement) =>
      [
        container.clientWidth,
        container.clientHeight,
        element.offsetLeft,
        element.offsetTop,
        (element.offsetParent as HTMLElement | null)?.offsetTop,
        element.offsetWidth,
        element.offsetHeight,
      ].join();
    let lastSize = measure(target);
    const observer = new ResizeObserver(() => {
      const nextTarget = container.querySelector<HTMLElement>(targetSelector);
      if (!nextTarget) return;
      const nextSize = measure(nextTarget);
      if (nextSize === lastSize) return;
      lastSize = nextSize;
      animationRef.current?.cancel();
      animationRef.current = null;
      placeIndicator(container, indicator, nextTarget);
    });
    observer.observe(container);
    observer.observe(target);
    for (const child of container.children) observer.observe(child);
    const stopObserving = () => observer.disconnect();

    const reducedMotion =
      window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
    // A zero-sized rect means the theme hides the indicator.
    if (!wasPositioned || reducedMotion || previousRect.width === 0) return stopObserving;

    const horizontal = axis === "x";
    const targetRect = target.getBoundingClientRect();
    const targetSize = Math.max(horizontal ? targetRect.width : targetRect.height, 1);
    const previousSize = horizontal ? previousRect.width : previousRect.height;
    const travel = horizontal
      ? previousRect.left + previousRect.width / 2 - (targetRect.left + targetRect.width / 2)
      : previousRect.top + previousRect.height / 2 - (targetRect.top + targetRect.height / 2);
    const startScale = previousSize / targetSize;

    if (Math.abs(travel) < 0.5 && Math.abs(startScale - 1) < 0.01) return stopObserving;

    // The farther the tab, the more the glass stretches toward it. Vertical
    // lists travel many rows, so their stretch grows more gently.
    const stretch =
      1 + Math.min((Math.abs(travel) / targetSize) * (horizontal ? 0.34 : 0.22), 0.42);

    const frame = (offset: number, distance: number, scale: number) => ({
      transform: horizontal
        ? `translateX(${distance}px) scaleX(${scale})`
        : `translateY(${distance}px) scaleY(${scale})`,
      offset,
    });

    const animation = indicator.animate(
      [
        frame(0, travel, startScale),
        // Long leading stretch while crossing the gap.
        frame(0.34, travel * 0.46, stretch),
        // The liquid compresses as it reaches the new tab.
        frame(0.62, travel * 0.08, 0.92),
        // A tiny elastic overshoot, then rest.
        frame(0.8, 0, 1.045),
        frame(1, 0, 1),
      ],
      {
        duration: horizontal ? 600 : 480,
        easing: "cubic-bezier(0.22, 0.86, 0.24, 1)",
      },
    );
    animationRef.current = animation;
    animation.onfinish = () => {
      if (animationRef.current === animation) animationRef.current = null;
    };
    animation.oncancel = () => {
      if (animationRef.current === animation) animationRef.current = null;
    };

    return stopObserving;
  }, [container, activeKey, targetSelector, axis]);

  useEffect(
    () => () => {
      animationRef.current?.cancel();
      animationRef.current = null;
    },
    [],
  );

  return useCallback((node: T | null) => setContainer(node), []);
}
