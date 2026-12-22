import { initials } from "../lib/format";

interface AvatarProps {
  name: string;
  size?: number;
  tone?: number;
  className?: string;
}

export function Avatar({ name, size = 36, tone = 0, className = "" }: AvatarProps) {
  const normalizedTone = ((tone % 6) + 6) % 6;
  return (
    <span
      className={`avatar tone-${normalizedTone} ${className}`.trim()}
      style={{
        width: size,
        height: size,
        fontSize: Math.max(10, Math.round(size * 0.31)),
        borderRadius: Math.max(8, Math.round(size * 0.3)),
      }}
      aria-hidden="true"
    >
      {initials(name)}
    </span>
  );
}

