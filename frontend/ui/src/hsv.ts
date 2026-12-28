// Colors as a picker moves through them: hue in degrees, saturation and value from 0 to 1.

export interface Rgb {
  r: number;
  g: number;
  b: number;
}

export interface Hsv {
  h: number;
  s: number;
  v: number;
}

export function toHsv({ r, g, b }: Rgb): Hsv {
  const most = Math.max(r, g, b);
  const d = most - Math.min(r, g, b);
  const turn = d === 0 ? 0 : most === r ? ((g - b) / d + 6) % 6 : most === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return { h: turn * 60, s: most === 0 ? 0 : d / most, v: most / 255 };
}

export function toRgb({ h, s, v }: Hsv): Rgb {
  const part = (n: number) => {
    const k = (n + h / 60) % 6;
    return Math.round(255 * v * (1 - s * Math.max(0, Math.min(k, 4 - k, 1))));
  };
  return { r: part(5), g: part(3), b: part(1) };
}
