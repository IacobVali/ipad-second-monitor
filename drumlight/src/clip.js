// A clip for bots: an animated vertical SVG, one scene per line. Text only, so a free Worker can make it.
export const LOOKS = {
  lantern: { back: "#221a45", shape: "#f6b930", ink: "#fffaf0" },
  cutouts: { back: "#a9d8e8", shape: "#d5342b", ink: "#221a45" },
  ledger: { back: "#fffaf0", shape: "#f6b930", ink: "#221a45" },
  marquee: { back: "#a3222a", shape: "#221a45", ink: "#ffe39a" },
};
export const PACES = { calm: 3.2, steady: 2.4, quick: 1.7 };

/// The order in a request's address, or the reason it can't be made.
export function order(query) {
  const lines = (query.get("script") ?? "").split("\n").map((l) => l.trim()).filter(Boolean);
  const look = query.get("look") ?? "lantern";
  const pace = query.get("pace") ?? "steady";
  if (!lines.length) return { error: "Add script=, with one line for each scene (%0A between lines)." };
  if (lines.length > 6 || lines.join("").length > 420) return { error: "A script has at most 6 lines and 420 characters." };
  if (!Object.hasOwn(LOOKS, look)) return { error: `look is one of: ${Object.keys(LOOKS).join(", ")}.` };
  if (!Object.hasOwn(PACES, pace)) return { error: `pace is one of: ${Object.keys(PACES).join(", ")}.` };
  return { lines, look, pace };
}

// Control characters aren't allowed in XML at all.
const safe = (s) => s.replace(/[\u0000-\u001f\u007f\ufffe\uffff]/g, " ").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

function wrap(line, most) {
  const rows = [""];
  for (const word of line.split(/\s+/)) {
    // By characters, not halves of one, so emoji stay whole.
    const letters = [...word];
    for (let i = 0; i < letters.length; i += most) {
      const part = letters.slice(i, i + most).join("");
      const longer = rows.at(-1) ? `${rows.at(-1)} ${part}` : part;
      if ([...longer].length > most) rows.push(part);
      else rows[rows.length - 1] = longer;
    }
  }
  return rows;
}

export function clip({ lines, look, pace }) {
  const { back, shape, ink } = LOOKS[look];
  const each = PACES[pace];
  const all = +(each * lines.length).toFixed(2);
  const share = 100 / lines.length;
  const scenes = lines.map((line, i) => {
    let size = 68;
    let rows = wrap(line, 11);
    while (rows.length * size * 1.15 > 560 && size > 24) {
      size -= 4;
      rows = wrap(line, Math.floor(750 / size));
    }
    const top = 540 - ((rows.length - 1) * size * 1.15) / 2;
    const text = rows.map((r, k) => `<tspan x="52" y="${Math.round(top + k * size * 1.15)}">${safe(r)}</tspan>`).join("");
    return `<g class="s" style="animation-delay:${+(i * each).toFixed(2)}s"><circle cx="${150 + ((i * 130) % 260)}" cy="215" r="105" fill="${shape}"/><text font-size="${size}" fill="${ink}">${text}</text></g>`;
  });
  // A single scene stays on screen; more take turns.
  const turn = lines.length === 1
    ? "0%{opacity:0;transform:translateY(30px)}12%,100%{opacity:1;transform:none}"
    : `0%{opacity:0;transform:translateY(30px)}${(share * 0.15).toFixed(2)}%,${(share * 0.98).toFixed(2)}%{opacity:1;transform:none}${share.toFixed(2)}%,100%{opacity:0;transform:none}`;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 540 960" width="540" height="960"><title>${safe(lines.join(" "))}</title><style>text{font-family:Caprasimo,Georgia,serif;font-weight:700}.s{opacity:0;animation:turn ${all}s infinite}@keyframes turn{${turn}}@keyframes run{from{transform:scaleX(0)}}.bar{animation:run ${all}s linear infinite}</style><rect width="540" height="960" fill="${back}"/>${scenes.join("")}<rect class="bar" x="0" y="948" width="540" height="12" fill="${shape}"/></svg>`;
}
