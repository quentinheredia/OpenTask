import { useCallback, useEffect, useRef, useState } from 'react';

const TOAST_MS = 8000;
const MAX_TOASTS = 3;

export type ToastTone = 'error' | 'info';

export interface Toast {
  id: number;
  message: string;
  tone: ToastTone;
}

/** Short-lived messages, newest last. Each removes itself after a while. */
export function useToasts() {
  const [toasts, setToasts] = useState<readonly Toast[]>([]);
  const nextId = useRef(0);
  const timers = useRef(new Set<number>());

  useEffect(() => {
    const pending = timers.current;
    return () => pending.forEach((timer) => window.clearTimeout(timer));
  }, []);

  const dismiss = useCallback((id: number) => {
    setToasts((shown) => shown.filter((toast) => toast.id !== id));
  }, []);

  const show = useCallback(
    (message: string, tone: ToastTone = 'error') => {
      const id = nextId.current;
      nextId.current += 1;
      setToasts((shown) => [...shown.slice(1 - MAX_TOASTS), { id, message, tone }]);
      const timer = window.setTimeout(() => {
        timers.current.delete(timer);
        dismiss(id);
      }, TOAST_MS);
      timers.current.add(timer);
    },
    [dismiss],
  );

  return { toasts, show, dismiss };
}
