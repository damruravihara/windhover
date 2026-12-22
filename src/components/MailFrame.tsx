import { useEffect, useRef, useState } from "react";

function useDarkTheme(): boolean {
  const read = () => document.documentElement.dataset.theme === "dark";
  const [dark, setDark] = useState(read);
  useEffect(() => {
    const observer = new MutationObserver(() => setDark(read()));
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-theme"],
    });
    return () => observer.disconnect();
  }, []);
  return dark;
}

interface MailFrameProps {
  html: string;
  onClick: (event: MouseEvent) => void;
}

/**
 * Shows a sender-designed message with its own styles, isolated from the app.
 * The sandbox never allows scripts; same-origin lets the app size the frame and
 * handle the links and shortcuts used inside it.
 */
export function MailFrame({ html, onClick }: MailFrameProps) {
  const frame = useRef<HTMLIFrameElement>(null);
  const click = useRef(onClick);
  click.current = onClick;
  const [height, setHeight] = useState(120);
  const [loads, setLoads] = useState(0);
  const dark = useDarkTheme();

  useEffect(() => {
    const element = frame.current;
    const doc = element?.contentDocument;
    const content = doc?.getElementById("windhover-mail");
    if (!element || !doc || !content) return;

    const measure = () => {
      const root = doc.documentElement;
      // Room for the sideways scrollbar of a message wider than the pane.
      const scrollbar = root.scrollWidth > root.clientWidth ? 18 : 0;
      // The wrapper, not the page: a sender's 100% height would tie it to the frame.
      const bottom = content.getBoundingClientRect().bottom + (doc.defaultView?.scrollY ?? 0);
      setHeight(Math.ceil(bottom) + scrollbar);
    };
    const handleClick = (event: MouseEvent) => click.current(event);
    const handleKey = (event: KeyboardEvent) => {
      if (!window.dispatchEvent(new KeyboardEvent("keydown", event))) event.preventDefault();
    };
    const observer = new ResizeObserver(measure);
    observer.observe(content);
    observer.observe(element);
    doc.addEventListener("click", handleClick);
    doc.addEventListener("keydown", handleKey);
    measure();
    // Pictures are turned back, so the frame's inversion does not reach them.
    doc.documentElement.classList.toggle("windhover-dark", dark);
    return () => {
      observer.disconnect();
      doc.removeEventListener("click", handleClick);
      doc.removeEventListener("keydown", handleKey);
    };
  }, [loads, dark]);

  return (
    <iframe
      ref={frame}
      className={`mail-frame${dark ? " is-dark" : ""}`}
      title="Message content"
      sandbox="allow-same-origin"
      srcDoc={html}
      style={{ height }}
      onLoad={() => setLoads((count) => count + 1)}
    />
  );
}
