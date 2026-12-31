import { useState } from 'react';

interface Props {
  label: string;
  value: number;
  /** Significant digits shown while the field is not being edited. */
  digits?: number;
  changed?: boolean;
  onCommit(value: number): void;
}

/** A number that is applied when the reader is done typing, not on every key. */
export function NumberField({ label, value, digits = 6, changed = false, onCommit }: Props) {
  const [draft, setDraft] = useState<string | null>(null);
  const shown = String(Number(value.toPrecision(digits)));

  const commit = () => {
    const parsed = Number(draft);
    if (draft !== null && draft !== shown && draft.trim() !== '' && Number.isFinite(parsed)) {
      onCommit(parsed);
    }
    setDraft(null);
  };

  return (
    <input
      aria-label={label}
      inputMode="decimal"
      className={changed ? 'changed' : undefined}
      value={draft ?? shown}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') e.currentTarget.blur();
        if (e.key === 'Escape') setDraft(null);
      }}
    />
  );
}
