import { useId } from "react";

/** The ExUI prompt mark on the translucent front of a project folder. */
export function ProjectMark({ className }: { className?: string }) {
  const id = useId();
  const ref = (name: string) => `url(#${id}-${name})`;
  const front = "M22 60C21 52 25 48 33 48H139C146 48 148 53 146 61L136 107Q134 117 123 117H39Q29 117 28 107Z";
  const paper = "M33 45Q33 37 41 37H111L128 54V100H33Z";
  return (
    <svg viewBox="0 0 168 144" fill="none" className={className} aria-hidden="true" focusable="false">
      <defs>
        <linearGradient id={id + "-back"} x2=".85" y2="1">
          <stop stopColor="#9cdeff" />
          <stop offset=".34" stopColor="#609af9" />
          <stop offset=".65" stopColor="#415add" />
          <stop offset="1" stopColor="#4874f8" />
        </linearGradient>
        <linearGradient id={id + "-paper"} x2=".28" y2="1">
          <stop stopColor="white" />
          <stop offset=".21" stopColor="#fafcff" />
          <stop offset=".6" stopColor="#bce5ff" />
          <stop offset="1" stopColor="#6892ee" />
        </linearGradient>
        <linearGradient id={id + "-body"} x1=".16" y1=".14" x2=".82" y2=".98">
          <stop stopColor="#a2f6ff" stopOpacity=".82" />
          <stop offset=".32" stopColor="#68cfff" stopOpacity=".83" />
          <stop offset=".67" stopColor="#5e9cff" stopOpacity=".89" />
          <stop offset="1" stopColor="#6d74ee" stopOpacity=".81" />
        </linearGradient>
        <linearGradient id={id + "-depth"} x1=".15" y1="0" x2=".15" y2="1">
          <stop stopColor="white" stopOpacity=".55" />
          <stop offset=".09" stopColor="white" stopOpacity=".08" />
          <stop offset=".79" stopColor="#447ee7" stopOpacity=".08" />
          <stop offset=".94" stopColor="#3463cc" stopOpacity=".25" />
          <stop offset="1" stopColor="#d8e9ff" stopOpacity=".55" />
        </linearGradient>
        <linearGradient id={id + "-rim"} x1=".08" y1="0" x2=".78" y2="1">
          <stop stopColor="white" />
          <stop offset=".38" stopColor="#eafcff" stopOpacity=".63" />
          <stop offset=".77" stopColor="white" stopOpacity=".28" />
          <stop offset="1" stopColor="#effaff" stopOpacity=".86" />
        </linearGradient>
        <linearGradient id={id + "-spark"} x1="0" y1="0" x2=".46" y2="1">
          <stop stopColor="white" stopOpacity=".5" />
          <stop offset=".95" stopColor="white" stopOpacity="0" />
        </linearGradient>
        <radialGradient id={id + "-light"} cx=".85" cy=".1" r=".95">
          <stop stopColor="#f3faff" stopOpacity=".78" />
          <stop offset=".65" stopColor="#bef5ff" stopOpacity=".11" />
          <stop offset="1" stopColor="#c7d8ff" stopOpacity="0" />
        </radialGradient>
        <filter id={id + "-shadow"} x="-50%" y="-200%" width="200%" height="500%">
          <feGaussianBlur stdDeviation="7" />
        </filter>
        <filter id={id + "-emboss"} x="-50%" y="-50%" width="200%" height="210%">
          <feDropShadow dx="0" dy="1.5" stdDeviation="1.6" floodColor="#124fba" floodOpacity=".36" />
        </filter>
      </defs>
      <g filter={ref("shadow")}>
        <ellipse cx="81" cy="119" rx="53" ry="6" fill="#3564ad" opacity=".24" />
        <ellipse cx="89" cy="116" rx="38" ry="5" fill="#87b8ff" opacity=".46" />
      </g>
      <g transform="rotate(-6 85 78)">
        <path d="M21 31Q21 18 34 18H59C68 18 68 29 79 29H126Q138 29 137 41L135 105Q134 117 122 117H39Q28 117 27 105Z"
          fill={ref("back")} stroke="#438fe7" strokeWidth="1.5" />
        <path d="M22 38V32Q22 19 34 19H59C68 19 68 30 79 30H126" stroke="white" strokeOpacity=".69" strokeWidth="1.8" />
        <path d={paper} fill="#d3e8ff" stroke="#eef6ff" strokeWidth="2" transform="rotate(-6 33 45) translate(-2 1)" />
        <path d={paper} fill={ref("paper")} stroke="white" strokeWidth="1.5" transform="rotate(4 40 46) translate(1 -4)" />
        <path d="M41 43H77M41 49H65" stroke="#d5e5fa" strokeWidth="2" strokeLinecap="round" transform="rotate(4 40 46) translate(1 -4)" />
      </g>
      <g transform="rotate(-2 84 84)">
        <path d={front} fill={ref("body")} stroke="#4087e2" strokeOpacity=".45" strokeWidth="2" />
        <path d={front} fill={ref("depth")} />
        <path d={front} fill={ref("light")} stroke={ref("rim")} strokeWidth="1.9" />
        <path d="M25 62Q24 51 34 51H129C99 52 94 60 80 76C63 94 49 101 31 98Z" fill={ref("spark")} />
        <path d="M34 110Q35 113 41 113H119Q129 113 131 107L141 62" stroke={ref("rim")} strokeOpacity=".62" strokeWidth="1.1" />
        <path d="M66 72L78 82L66 92M86 93H100" stroke="white" strokeWidth="6.5" strokeLinecap="round" strokeLinejoin="round" filter={ref("emboss")} />
      </g>
    </svg>
  );
}
