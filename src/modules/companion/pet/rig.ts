/**
 * The pet's drawing: one rig shared by every pet (body, head, ears, eyes,
 * mouth, arms, tail) plus its props (headphones, laptop, broom…). Moods and
 * tricks are CSS classes on the <svg>; only transforms and opacity animate.
 * Built as a string once per pet, then left alone by React.
 */

export type PetKind = "pup" | "kitty" | "bunny" | "mochi" | "ember" | "puff";
export const PET_KINDS: PetKind[] = ["pup", "kitty", "bunny", "mochi", "ember", "puff"];

/** [id, light, main, dark, accent (ears)] */
export const THEMES = [
  ["cream", "#fff4dc", "#f6d9a8", "#d9a56a", "#b9793f"],
  ["mint", "#d8fbe9", "#8fe3bd", "#3fae86", "#2f8f6c"],
  ["peach", "#ffe3d3", "#ffb08a", "#e57a50", "#c45a33"],
  ["lilac", "#f1e6ff", "#c9a8ff", "#8d68d9", "#6f4fbf"],
  ["sky", "#e6f3ff", "#a7d3ff", "#5b9fe0", "#3f7fc0"],
  ["rose", "#ffe1ec", "#ff9cc0", "#e0608f", "#bf4473"],
  ["cocoa", "#e9d6c6", "#b48a6a", "#7b5640", "#5a3c2b"],
] as const;
export type ThemeId = (typeof THEMES)[number][0];

/** Each pet's own colour, the first time it is chosen. */
export const DEFAULT_THEME: Record<PetKind, ThemeId> = { pup: "cream", kitty: "lilac", bunny: "rose", mochi: "mint", ember: "peach", puff: "sky" };

export const isPetKind = (k: string): k is PetKind => (PET_KINDS as string[]).includes(k);

export function themeVars(theme: string): Record<string, string> {
  const t = THEMES.find((x) => x[0] === theme) ?? THEMES[0];
  return { "--c1": t[1], "--c2": t[2], "--c3": t[3], "--ear": t[4] };
}

const ANIMALS: PetKind[] = ["pup", "kitty", "bunny"];

/** Where the key light (top left) glints on each pet's head: cx, cy, rx, ry. */
const GLINT: Record<PetKind, [number, number, number, number]> = {
  pup: [78, 80, 15, 9],
  kitty: [78, 84, 14, 9],
  bunny: [80, 88, 13, 8],
  mochi: [74, 84, 17, 10],
  ember: [84, 74, 10, 14],
  puff: [72, 104, 15, 9],
};

function shape(kind: PetKind, fill: string) {
  const muzzle = `<ellipse cx="100" cy="132" rx="22" ry="15" fill="var(--c1)"/>`;
  switch (kind) {
    case "pup":
      return {
        back: `<path class="tail" d="M132 158c14-2 24-12 26-24 2 10-6 26-24 30z" fill="var(--c3)"/>`,
        ears: `<path class="earL" d="M62 72c-18 2-26 30-18 50 6 12 18 6 22-6 4-14 4-34-4-44z" fill="var(--ear)"/><path class="earR" d="M138 72c18 2 26 30 18 50-6 12-18 6-22-6-4-14-4-34 4-44z" fill="var(--ear)"/>`,
        body: `<ellipse cx="100" cy="160" rx="38" ry="22" ${fill}/><circle cx="100" cy="110" r="52" ${fill}/>${muzzle}<ellipse cx="100" cy="125" rx="6.5" ry="4.8" fill="#2a1f1a"/><ellipse cx="98" cy="123.3" rx="2.2" ry="1.2" fill="#fff" opacity=".7"/><g fill="var(--c3)" opacity=".55"><circle cx="88" cy="131" r="1.1"/><circle cx="85" cy="135" r="1.1"/><circle cx="89" cy="137" r="1.1"/><circle cx="112" cy="131" r="1.1"/><circle cx="115" cy="135" r="1.1"/><circle cx="111" cy="137" r="1.1"/></g>`,
        front: "",
      };
    case "kitty":
      return {
        back: `<path class="tail" d="M134 160c22 0 34-16 30-34-2-8-10-8-10 0 2 12-6 22-20 24z" fill="var(--c3)"/>`,
        ears: `<g class="earL"><path d="M58 92l4-44 34 24z" fill="var(--c2)"/><path d="M64 84l3-24 18 14z" fill="#ffb3c9"/></g><g class="earR"><path d="M142 92l-4-44-34 24z" fill="var(--c2)"/><path d="M136 84l-3-24-18 14z" fill="#ffb3c9"/></g>`,
        body: `<ellipse cx="100" cy="160" rx="36" ry="22" ${fill}/><circle cx="100" cy="112" r="50" ${fill}/><path d="M97 126h6l-3 4z" fill="#ff7aa8"/><circle cx="99" cy="126.6" r=".9" fill="#fff" opacity=".7"/>`,
        front: `<g stroke="var(--c3)" stroke-width="2" stroke-linecap="round" opacity=".8"><path d="M62 128l-18-3M62 134l-18 3M138 128l18-3M138 134l18 3"/></g>`,
      };
    case "bunny":
      return {
        back: `<circle class="tail" cx="136" cy="166" r="11" fill="var(--c1)"/>`,
        ears: `<g class="earL"><ellipse cx="80" cy="50" rx="13" ry="36" fill="var(--c2)" transform="rotate(-10 80 50)"/><ellipse cx="80" cy="54" rx="6" ry="24" fill="#ffb3c9" transform="rotate(-10 80 54)"/></g><g class="earR"><ellipse cx="120" cy="50" rx="13" ry="36" fill="var(--c2)" transform="rotate(10 120 50)"/><ellipse cx="120" cy="54" rx="6" ry="24" fill="#ffb3c9" transform="rotate(10 120 54)"/></g>`,
        body: `<ellipse cx="100" cy="160" rx="36" ry="22" ${fill}/><circle cx="100" cy="114" r="48" ${fill}/><ellipse cx="100" cy="126" rx="4.5" ry="3.5" fill="#ff7aa8"/><ellipse cx="98.8" cy="125" rx="1.4" ry=".8" fill="#fff" opacity=".7"/>`,
        front: "",
      };
    case "mochi":
      return { back: "", ears: `<g class="tuft"><path d="M100 62c0-10 2-16 6-22" stroke="var(--c3)" stroke-width="4" fill="none" stroke-linecap="round"/><path d="M106 40c10-8 24-6 26 2-8 8-20 8-26-2z" fill="var(--c2)"/></g>`, body: `<path d="M100 60c40 0 66 30 66 66 0 30-22 46-66 46s-66-16-66-46c0-36 26-66 66-66z" ${fill}/>`, front: "" };
    case "ember":
      return { back: "", ears: `<g class="tuft"><path d="M100 44c6 8 6 16 0 22-6-6-6-14 0-22z" fill="#fff3c4" opacity=".9"/></g>`, body: `<path d="M100 40c10 22 34 34 46 58 18 36-6 74-46 74s-64-38-46-74c8-16 22-22 26-40 4 14 10 20 14 22 2-16 0-28 6-40z" ${fill}/>`, front: "" };
    case "puff":
      return { back: "", ears: `<g class="tuft"><circle cx="104" cy="74" r="8" fill="var(--c1)"/><circle cx="114" cy="68" r="6" fill="var(--c1)"/></g>`, body: `<path d="M52 172c-22 0-30-28-12-40-6-26 22-44 40-30 8-24 46-24 52 2 20-10 42 8 34 30 20 8 14 38-8 38z" ${fill}/>`, front: "" };
  }
}

export const MOUTHS = {
  smile: "M92 139q8 7 16 0",
  open: "M93 137q7 11 14 0q-7 4-14 0z",
  grin: "M88 135q12 15 24 0z",
  flat: "M93 140h14",
  o: "M100 135a5 6 0 1 0 0.1 0z",
  wavy: "M89 141q4-4 7 0t7 0t7 0",
  cat: "M92 138q4 4 8 0q4 4 8 0",
  frown: "M92 142q8-7 16 0",
  tongue: "M90 135q10 12 20 0z",
} as const;
export type Mouth = keyof typeof MOUTHS;
export const FILLED_MOUTHS: Mouth[] = ["open", "grin", "o", "tongue"];

let uid = 0;

/** The pet's SVG content (the <svg> element itself is React's). */
export function rig(kind: PetKind): string {
  const gid = `pet-g${++uid}`;
  const s = shape(kind, `fill="url(#${gid})"`);
  // The same silhouette again, lit from behind: a soft rim of light, as on clay.
  const rim = shape(kind, `fill="url(#${gid}r)"`).body;
  const [gx, gy, grx, gry] = GLINT[kind];
  const y = ANIMALS.includes(kind) ? 108 : 116;
  const confetti = Array.from({ length: 10 }, (_, i) => {
    const a = (i / 10) * Math.PI * 2;
    const d = 64 + (i % 3) * 16;
    const c = ["#ff8fb8", "#8ef0c4", "#ffd36b", "#8cc8ff"][i % 4];
    return `<rect class="cf" x="98" y="80" width="6" height="10" rx="2" fill="${c}" style="--dx:${(Math.cos(a) * d).toFixed(1)}px;--dy:${(Math.sin(a) * d - 30).toFixed(1)}px"/>`;
  }).join("");
  const eye = (x: number) =>
    `<g class="eye"><ellipse cx="${x}" cy="${y}" rx="7.5" ry="9.5" fill="url(#${gid}e)"/><ellipse cx="${x + 2.6}" cy="${y - 4}" rx="3.2" ry="3.6" fill="#fff"/><circle cx="${x - 2.4}" cy="${y + 3.4}" r="1.4" fill="#fff" opacity=".75"/><ellipse cx="${x}" cy="${y + 7}" rx="5" ry="1.6" fill="#7f8cff" opacity=".35"/></g>`;
  const star = (x: number) => `<path d="M${x} ${y - 9}l2.6 6 6.4.6-4.8 4.2 1.4 6.4-5.6-3.4-5.6 3.4 1.4-6.4-4.8-4.2 6.4-.6z" fill="#ffd36b" stroke="#c99a2e" stroke-width="1"/>`;
  const heart = (x: number) => `<path d="M${x} ${y + 6}l-8-7c-5-5 0-12 5-9 2 1 3 3 3 3s1-2 3-3c5-3 10 4 5 9z" fill="#ff5d8f"/>`;
  return `<defs>
<radialGradient id="${gid}" cx="38%" cy="28%" r="85%"><stop offset="0" stop-color="var(--c1)"/><stop offset=".42" stop-color="var(--c2)"/><stop offset=".84" stop-color="var(--c3)"/><stop offset="1" stop-color="var(--ear)"/></radialGradient>
<radialGradient id="${gid}r" cx="44%" cy="40%" r="62%"><stop offset=".78" stop-color="#fff" stop-opacity="0"/><stop offset=".94" stop-color="#fff" stop-opacity=".22"/><stop offset="1" stop-color="#fff" stop-opacity=".05"/></radialGradient>
<radialGradient id="${gid}s"><stop offset="0" stop-color="#fff" stop-opacity=".9"/><stop offset=".5" stop-color="#fff" stop-opacity=".35"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient>
<radialGradient id="${gid}a"><stop offset="0" stop-color="#000" stop-opacity=".5"/><stop offset=".6" stop-color="#000" stop-opacity=".18"/><stop offset="1" stop-color="#000" stop-opacity="0"/></radialGradient>
<linearGradient id="${gid}l" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="var(--c2)"/><stop offset="1" stop-color="var(--ear)"/></linearGradient>
<radialGradient id="${gid}e" cx="40%" cy="32%" r="75%"><stop offset="0" stop-color="#3b4560"/><stop offset=".55" stop-color="#151a26"/><stop offset="1" stop-color="#05070b"/></radialGradient>
</defs>
<g class="p-sun prop"><circle cx="160" cy="40" r="16" fill="#ffd36b"/><g stroke="#ffd36b" stroke-width="3" stroke-linecap="round"><path d="M160 14v-6M160 72v-6M134 40h-6M192 40h-6M142 22l-4-4M182 62l-4-4M142 58l-4 4M182 18l-4 4"/></g></g>
<g class="whole">
  <ellipse class="shadow" cx="100" cy="182" rx="50" ry="8" fill="url(#${gid}a)"/>
  <g class="bodyg">
    ${s.back}
    <ellipse cx="82" cy="178" rx="12" ry="6" fill="url(#${gid}l)"/><ellipse cx="118" cy="178" rx="12" ry="6" fill="url(#${gid}l)"/>
    <path class="toes" d="M78 176v4M82 175.5v4.5M86 176v4M114 176v4M118 175.5v4.5M122 176v4" stroke="#141821" stroke-opacity=".28" stroke-width="1.3" stroke-linecap="round"/>
    <g class="head">
      ${s.ears}
      ${s.body}
      <g class="light" pointer-events="none">${rim}<ellipse class="glint" cx="${gx}" cy="${gy}" rx="${grx}" ry="${gry}" fill="url(#${gid}s)"/></g>
      <ellipse class="cheek" cx="70" cy="${y + 16}" rx="9" ry="5" fill="#ff7aa8"/><ellipse class="cheek" cx="130" cy="${y + 16}" rx="9" ry="5" fill="#ff7aa8"/>
      <ellipse class="belly" cx="100" cy="166" rx="20" ry="11" fill="var(--c1)" opacity=".75"/>
      ${ANIMALS.includes(kind) ? `<path class="tuftline" d="M90 63q5-9 10-3M98 61q5-10 11-2" stroke="var(--c3)" stroke-opacity=".55" stroke-width="2.4" fill="none" stroke-linecap="round"/>` : ""}
      <path class="brows" d="M71 ${y - 17}q8-5 15-1M114 ${y - 18}q7-4 15 1" stroke="var(--c3)" stroke-opacity=".6" stroke-width="2.6" fill="none" stroke-linecap="round"/>
      <g class="eyes">${eye(80)}${eye(120)}</g>
      <g class="x-happy prop"><path d="M72 ${y + 2}q8-10 16 0M112 ${y + 2}q8-10 16 0" stroke="#141821" stroke-width="3.6" fill="none" stroke-linecap="round"/></g>
      <g class="x-wink prop"><path d="M112 ${y + 1}q8-8 16 0" stroke="#141821" stroke-width="3.6" fill="none" stroke-linecap="round"/></g>
      <g class="x-star prop">${star(80)}${star(120)}</g>
      <g class="x-heart prop">${heart(80)}${heart(120)}</g>
      <g class="x-dizzy prop" stroke="#141821" stroke-width="3" stroke-linecap="round"><path d="M74 ${y - 6}l12 12M86 ${y - 6}l-12 12M114 ${y - 6}l12 12M126 ${y - 6}l-12 12"/></g>
      <g class="x-sleep prop"><path d="M72 ${y + 2}q8 6 16 0M112 ${y + 2}q8 6 16 0" stroke="#141821" stroke-width="3.5" fill="none" stroke-linecap="round"/></g>
      <g class="lids"><path d="M71 ${y - 4}h18M111 ${y - 4}h18" stroke="var(--c3)" stroke-width="7" stroke-linecap="round"/></g>
      <g class="x-cry prop" stroke="#141821" stroke-width="3.6" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M73 ${y - 6}l11 6-11 6M127 ${y - 6}l-11 6 11 6"/></g>
      <g class="x-half prop"><path d="M70 ${y - 11}h20v8q-10 4-20 0z" fill="var(--c2)"/><path d="M110 ${y - 11}h20v8q-10 4-20 0z" fill="var(--c2)"/><path d="M71 ${y - 3}q9 3 18 0M111 ${y - 3}q9 3 18 0" stroke="#141821" stroke-width="2.6" fill="none" stroke-linecap="round"/></g>
      <g class="p-tears prop"><path d="M76 ${y + 9}q-4 16-2 34" stroke="#5cb8ff" stroke-width="5" fill="none" stroke-linecap="round" opacity=".9"/><path d="M124 ${y + 9}q4 16 2 34" stroke="#5cb8ff" stroke-width="5" fill="none" stroke-linecap="round" opacity=".9"/><path class="tear1" d="M72 ${y + 44}c3 5 4 8 1 10-3 1-5-2-4-5z" fill="#5cb8ff"/><path class="tear2" d="M128 ${y + 44}c-3 5-4 8-1 10 3 1 5-2 4-5z" fill="#5cb8ff"/></g>
      <ellipse class="p-flush prop" cx="70" cy="${y + 16}" rx="13" ry="7" fill="#ff3b30" opacity=".45"/><ellipse class="p-flush prop" cx="130" cy="${y + 16}" rx="13" ry="7" fill="#ff3b30" opacity=".45"/>
      <g class="x-brows prop"><path d="M70 ${y - 16}l18 6M130 ${y - 16}l-18 6" stroke="#141821" stroke-width="4" stroke-linecap="round"/></g>
      <path class="mouth" d="${MOUTHS.smile}" stroke="#141821" stroke-width="3.2" fill="#141821" fill-opacity="0" stroke-linecap="round" stroke-linejoin="round"/>
      <path class="x-tongue prop" d="M97 141q3 7 6 0z" fill="#ff7aa8"/>
      ${s.front}
      <g class="p-phones prop"><path d="M52 102c0-44 96-44 96 0" stroke="#20242e" stroke-width="7" fill="none" stroke-linecap="round"/><rect x="42" y="96" width="16" height="26" rx="7" fill="#ff8fb8"/><rect x="142" y="96" width="16" height="26" rx="7" fill="#ff8fb8"/></g>
      <g class="p-cap prop"><path d="M66 70q34-44 70 0z" fill="#7d8cff"/><circle cx="142" cy="66" r="7" fill="#fff"/></g>
      <g class="p-sweat prop"><path d="M150 88c4 6 6 10 2 13-4 2-7-2-5-6z" fill="#8cc8ff"/></g>
      <g class="p-shades prop"><rect x="66" y="${y - 8}" width="28" height="15" rx="6" fill="#141821"/><rect x="106" y="${y - 8}" width="28" height="15" rx="6" fill="#141821"/><path d="M94 ${y - 2}h12" stroke="#141821" stroke-width="3"/></g>
    </g>
    <ellipse class="armL" cx="58" cy="150" rx="10" ry="14" fill="url(#${gid}l)"/>
    <ellipse class="armR" cx="142" cy="150" rx="10" ry="14" fill="url(#${gid}l)"/>
  </g>
  <g class="p-laptop prop"><rect x="58" y="160" width="84" height="8" rx="3" fill="#2a2f3a"/><path d="M66 160l8-30h52l8 30z" fill="#3a4150"/><rect class="glow" x="80" y="136" width="40" height="18" rx="3" fill="#8ef0c4" opacity=".7"/></g>
  <g class="p-water prop"><path d="M160 128h20l-3 34h-14z" fill="#cfe8ff" opacity=".85"/><path d="M162 140h16l-2 20h-12z" fill="#6fb6ff"/></g>
  <g class="p-sign prop"><rect x="150" y="70" width="44" height="34" rx="6" fill="#fff"/><circle cx="172" cy="87" r="11" stroke="#141821" stroke-width="2.5" fill="none"/><path d="M172 80v8l5 3" stroke="#141821" stroke-width="2.5" fill="none" stroke-linecap="round"/><rect x="168" y="104" width="4" height="26" fill="#c9cfd8"/></g>
  <g class="p-broom prop"><rect x="152" y="100" width="5" height="64" rx="2" fill="#c08a52" transform="rotate(20 154 132)"/><path d="M154 160l22-4 6 20-26 4z" fill="#ffd36b"/></g>
  <g class="p-trophy prop"><path d="M30 54h28v10a14 14 0 0 1-28 0z" fill="#ffd36b"/><rect x="40" y="76" width="8" height="10" fill="#ffd36b"/><rect x="34" y="86" width="20" height="5" rx="2" fill="#e0b24a"/></g>
  <g class="p-whistle prop"><rect x="150" y="84" width="26" height="12" rx="6" fill="#ffd36b"/><circle cx="176" cy="90" r="7" fill="#ffd36b"/></g>
  <g class="p-bone prop"><path d="M150 150h20a5 5 0 1 1 4 6 5 5 0 1 1-4 6h-20a5 5 0 1 1-4-6 5 5 0 1 1 4-6z" fill="#fff4dc" stroke="#d9c6a5" stroke-width="1.5"/></g>
</g>
<g class="p-notes prop"><text class="note1" x="150" y="78" font-size="22" fill="#ff8fb8">♪</text><text class="note2" x="36" y="84" font-size="20" fill="#8cc8ff">♫</text></g>
<g class="p-zzz prop" font-weight="800" fill="#cfd6ff"><text class="z1" x="142" y="70" font-size="20">z</text><text class="z2" x="154" y="56" font-size="16">z</text></g>
<g class="p-bang prop"><circle cx="162" cy="52" r="16" fill="#ffb36b"/><text x="162" y="60" text-anchor="middle" font-size="22" font-weight="800" fill="#141821">!</text></g>
<g class="p-hearts prop" fill="#ff7aa8"><path class="h1" d="M150 66c-6-8-18-2-12 8l12 10 12-10c6-10-6-16-12-8z"/><path class="h2" d="M48 72c-5-6-14-1-9 6l9 8 9-8c5-7-4-12-9-6z"/></g>
<g class="p-dust prop" fill="#c9cfd8"><circle class="d1" cx="178" cy="174" r="5"/><circle class="d2" cx="170" cy="178" r="4"/></g>
<g class="p-steam prop" fill="#e8ecf3"><circle class="s1" cx="58" cy="52" r="7"/><circle class="s2" cx="142" cy="52" r="7"/><circle class="s3" cx="150" cy="40" r="5"/></g>
<g class="p-dots prop" fill="#cfd6ff"><circle class="d1" cx="146" cy="60" r="4"/><circle class="d2" cx="158" cy="60" r="4"/><circle class="d3" cx="170" cy="60" r="4"/></g>
<g class="p-sparkle prop" fill="#ffd36b"><path class="k1" d="M40 60l3 8 8 3-8 3-3 8-3-8-8-3 8-3z"/><path class="k2" d="M160 50l2.4 6 6 2.4-6 2.4-2.4 6-2.4-6-6-2.4 6-2.4z"/></g>
<g class="p-question prop"><text x="150" y="62" font-size="30" font-weight="800" fill="#cfd6ff">?</text></g>
<g class="p-confetti prop">${confetti}</g>`;
}
