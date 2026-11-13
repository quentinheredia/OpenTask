import { useEffect, useRef } from 'react';

interface SparklineCanvasProps {
  samples: readonly number[];
  maxValue?: number;
  width?: number;
  height?: number;
  strokeColor?: string;
  label?: string;
}

export function SparklineCanvas({
  samples,
  maxValue = 100,
  width = 240,
  height = 44,
  strokeColor,
  label,
}: SparklineCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) {
      return;
    }
    const ctx = canvas.getContext('2d');
    if (!ctx) {
      return;
    }

    const dpr = typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1;
    canvas.width = width * dpr;
    canvas.height = height * dpr;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);

    if (samples.length === 0) {
      return;
    }

    const latest = samples[samples.length - 1] ?? 0;
    const resolvedStroke =
      strokeColor ?? (latest >= 85 ? '#EF4444' : latest >= 50 ? '#F59E0B' : '#38BDF8');

    const count = samples.length;
    const denom = Math.max(1, count - 1);
    const scaleMax = Math.max(1, maxValue);

    ctx.beginPath();
    for (let i = 0; i < count; i += 1) {
      const x = (i / denom) * width;
      const clamped = Math.max(0, Math.min(scaleMax, samples[i] ?? 0));
      const y = height - (clamped / scaleMax) * (height - 4) - 2;
      if (i === 0) {
        ctx.moveTo(x, y);
      } else {
        ctx.lineTo(x, y);
      }
    }

    ctx.strokeStyle = resolvedStroke;
    ctx.lineWidth = 1.75;
    ctx.lineJoin = 'round';
    ctx.stroke();

    ctx.lineTo(width, height);
    ctx.lineTo(0, height);
    ctx.closePath();

    const grad = ctx.createLinearGradient(0, 0, 0, height);
    grad.addColorStop(0, `${resolvedStroke}44`);
    grad.addColorStop(1, `${resolvedStroke}04`);
    ctx.fillStyle = grad;
    ctx.fill();
  }, [samples, maxValue, width, height, strokeColor]);

  return (
    <canvas
      ref={canvasRef}
      aria-label={label ?? 'Metric sparkline'}
      style={{ width: `${width}px`, height: `${height}px`, display: 'block' }}
    />
  );
}

