export interface Point {
  x: number;
  y: number;
}

/**
 * A smooth line through every point that never rises above or dips below its
 * neighbours (Fritsch-Carlson), so a peak on screen is a peak that was measured.
 */
export function smoothPath(points: readonly Point[]): string {
  if (points.length === 0) {
    return '';
  }
  const slopes = points.slice(1).map((p, i) => (p.y - points[i].y) / (p.x - points[i].x));
  const tangents = points.map((_, i) => {
    const before = slopes[i - 1];
    const after = slopes[i];
    if (before === undefined || after === undefined || before * after <= 0) {
      return 0;
    }
    return (2 * before * after) / (before + after);
  });
  let path = `M${at(points[0].x, points[0].y)}`;
  for (let i = 1; i < points.length; i += 1) {
    const from = points[i - 1];
    const to = points[i];
    const third = (to.x - from.x) / 3;
    path += `C${at(from.x + third, from.y + tangents[i - 1] * third)} ${at(
      to.x - third,
      to.y - tangents[i] * third,
    )} ${at(to.x, to.y)}`;
  }
  return path;
}

function at(x: number, y: number): string {
  return `${x.toFixed(2)},${y.toFixed(2)}`;
}
