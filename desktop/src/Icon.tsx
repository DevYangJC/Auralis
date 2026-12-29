import type { SVGProps } from "react";

type IconProps = SVGProps<SVGSVGElement> & { size?: number };

function base({ size = 20, ...props }: IconProps) {
  return {
    width: size,
    height: size,
    viewBox: "0 0 24 24",
    fill: "none",
    stroke: "currentColor",
    strokeWidth: 1.7,
    strokeLinecap: "round" as const,
    strokeLinejoin: "round" as const,
    ...props,
  };
}

export function MicIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <rect x="9" y="3" width="6" height="11" rx="3" />
      <path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3M8.5 21h7" />
    </svg>
  );
}

export function SettingsIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <circle cx="12" cy="12" r="3.1" />
      <path d="M19.4 15a1.7 1.7 0 0 0 .34 1.87l.06.06-2.87 2.87-.06-.06A1.7 1.7 0 0 0 15 19.4a1.7 1.7 0 0 0-1 .6 1.7 1.7 0 0 0-.4 1.1V21h-4v-.1A1.7 1.7 0 0 0 8.6 19.4a1.7 1.7 0 0 0-1.87.34l-.06.06-2.87-2.87.06-.06A1.7 1.7 0 0 0 4.2 15a1.7 1.7 0 0 0-.6-1 1.7 1.7 0 0 0-1.1-.4H2.4v-4h.1A1.7 1.7 0 0 0 4.2 8.6a1.7 1.7 0 0 0-.34-1.87l-.06-.06 2.87-2.87.06.06A1.7 1.7 0 0 0 8.6 4.2a1.7 1.7 0 0 0 1-.6 1.7 1.7 0 0 0 .4-1.1V2.4h4v.1A1.7 1.7 0 0 0 15.4 4.2a1.7 1.7 0 0 0 1.87-.34l.06-.06 2.87 2.87-.06.06A1.7 1.7 0 0 0 19.8 8.6a1.7 1.7 0 0 0 .6 1 1.7 1.7 0 0 0 1.1.4h.1v4h-.1a1.7 1.7 0 0 0-1.5.6Z" />
    </svg>
  );
}

export function LogsIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M6 3.5h9.5L20 8v12.5H6z" />
      <path d="M15 3.5V8h4.5M9 12h6M9 16h8" />
    </svg>
  );
}

export function ChannelsIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <circle cx="6" cy="6" r="2.5" />
      <circle cx="18" cy="6" r="2.5" />
      <circle cx="12" cy="18" r="2.5" />
      <path d="M8.5 6h7M7.2 8.1l3.6 7.8M16.8 8.1l-3.6 7.8" />
    </svg>
  );
}

export function PlusIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M12 5v14M5 12h14" />
    </svg>
  );
}

export function EditIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="m14.8 5.2 4 4M5 19l3.9-.8L19 8.1 15.9 5 5.9 15.1Z" />
    </svg>
  );
}

export function TrashIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M4.5 7h15M9 7V4.5h6V7M7 7l.8 12.5h8.4L17 7M10 10.5v6M14 10.5v6" />
    </svg>
  );
}

export function CheckIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="m5 12.5 4.2 4.2L19 6.8" />
    </svg>
  );
}

export function SparkIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M12 3.5c.6 4.9 2.6 7 7.5 7.5-4.9.6-6.9 2.6-7.5 7.5-.6-4.9-2.6-6.9-7.5-7.5 4.9-.5 6.9-2.6 7.5-7.5ZM18.5 16.5c.2 1.7.9 2.4 2.5 2.5-1.6.2-2.3.9-2.5 2.5-.2-1.6-.9-2.3-2.5-2.5 1.6-.1 2.3-.8 2.5-2.5Z" />
    </svg>
  );
}

export function PowerIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M12 3v8" />
      <path d="M7.2 5.7a8 8 0 1 0 9.6 0" />
    </svg>
  );
}

export function RefreshIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M20 7v5h-5" />
      <path d="M4.6 9A8 8 0 0 1 19 7l1 5M4 17v-5h5" />
      <path d="M19.4 15A8 8 0 0 1 5 17l-1-5" />
    </svg>
  );
}

export function ShieldIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M12 3 5 5.8v5.4c0 4.5 3 7.9 7 9.8 4-1.9 7-5.3 7-9.8V5.8Z" />
      <path d="m9.2 12 1.9 1.9 3.9-4" />
    </svg>
  );
}

export function FolderIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M3.5 6.5h6l2 2.2h9v10.8h-17z" />
    </svg>
  );
}

export function ArrowIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M5 12h13M13 7l5 5-5 5" />
    </svg>
  );
}

export function CloseIcon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="m6 6 12 12M18 6 6 18" />
    </svg>
  );
}

export function MinimizeIcon(props: IconProps) {
  return <svg {...base(props)}><path d="M5 12h14" /></svg>;
}

export function MaximizeIcon(props: IconProps) {
  return <svg {...base(props)}><rect x="5" y="5" width="14" height="14" rx="1" /></svg>;
}

export function Logo({ size = 44 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 256 256" role="img" aria-label="Auralis">
      <defs>
        <radialGradient id="logo-bg" cx="50%" cy="34%" r="82%">
          <stop offset="0" stopColor="#173354" />
          <stop offset="0.48" stopColor="#0B1C33" />
          <stop offset="1" stopColor="#07111F" />
        </radialGradient>
        <linearGradient id="logo-aurora" x1="32" y1="24" x2="224" y2="232" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#38D9FF" />
          <stop offset="0.52" stopColor="#7D9BFF" />
          <stop offset="1" stopColor="#9A7BFF" />
        </linearGradient>
        <linearGradient id="logo-gold" x1="88" y1="148" x2="174" y2="196" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#F8E7BD" />
          <stop offset="1" stopColor="#D6AE67" />
        </linearGradient>
        <filter id="logo-glow" x="-60%" y="-60%" width="220%" height="220%">
          <feGaussianBlur stdDeviation="7" result="blur" />
          <feMerge>
            <feMergeNode in="blur" />
            <feMergeNode in="SourceGraphic" />
          </feMerge>
        </filter>
        <clipPath id="logo-tile">
          <rect x="8" y="8" width="240" height="240" rx="58" />
        </clipPath>
      </defs>
      <g clipPath="url(#logo-tile)">
        <rect x="8" y="8" width="240" height="240" rx="58" fill="url(#logo-bg)" />
        <circle cx="128" cy="118" r="110" fill="#38D9FF" opacity="0.07" />
        <path d="M-8 218C42 154 83 152 121 182c38 30 85 27 143-34v118H-8Z" fill="#38D9FF" opacity=".055" />
        <path d="M-4 72C47 30 88 21 130 44c36 20 74 10 130-25v83C191 151 145 155 108 133 66 108 36 111-4 142Z" fill="#8B7CFF" opacity=".07" />
        <circle cx="128" cy="128" r="94" fill="none" stroke="#C9D7EE" strokeOpacity=".14" strokeWidth="1.5" />
        <path d="M64 112A72 72 0 0 1 176 74" fill="none" stroke="url(#logo-aurora)" strokeWidth="3" strokeLinecap="round" opacity=".72" />
        <path d="M195 145A72 72 0 0 1 86 185" fill="none" stroke="#E9C88A" strokeWidth="2" strokeLinecap="round" opacity=".64" />
        <path d="M128 35v16M128 205v16M35 128h16M205 128h16" stroke="#EAF3FF" strokeWidth="2" strokeLinecap="round" opacity=".34" />
        <g filter="url(#logo-glow)">
          <path d="M171 186 133 78c-2.3-6.8-9.7-6.8-12 0l-38 108" fill="none" stroke="url(#logo-aurora)" strokeWidth="13" strokeLinecap="round" strokeLinejoin="round" />
          <path d="M83 160h90" fill="none" stroke="url(#logo-gold)" strokeWidth="10" strokeLinecap="round" />
        </g>
        <path d="M131 52 147 69l-16 17-16-17Z" fill="#07111F" stroke="url(#logo-aurora)" strokeWidth="3" />
        <circle cx="131" cy="69" r="5" fill="#F5F7FB" />
      </g>
      <rect x="8.75" y="8.75" width="238.5" height="238.5" rx="57.25" fill="none" stroke="#D9E7FA" strokeOpacity=".18" strokeWidth="1.5" />
    </svg>
  );
}
