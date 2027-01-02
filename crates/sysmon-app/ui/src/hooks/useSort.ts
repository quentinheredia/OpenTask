import { useState } from 'react';
import type { SortDirection, SortField } from '../components/ProcessTable';

/** Which column a process table is sorted by. Picking the same one again reverses it. */
export function useSort(initial: SortField) {
  const [field, setField] = useState<SortField>(initial);
  const [direction, setDirection] = useState<SortDirection>('desc');

  const change = (next: SortField) => {
    if (next === field) {
      setDirection((prev) => (prev === 'desc' ? 'asc' : 'desc'));
    } else {
      setField(next);
      setDirection(next === 'name' || next === 'pid' ? 'asc' : 'desc');
    }
  };

  return { field, direction, change };
}
