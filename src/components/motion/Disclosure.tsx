import { useId, useState, type ReactNode } from 'react';
import { ChevronRight } from 'lucide-react';
import { Presence } from './Presence';

export function Disclosure({ label, className, children }: { label: string; className: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return <div className={className}>
    <button type="button" className="disclosure-trigger" aria-expanded={open} aria-controls={open ? id : undefined}
      onClick={() => setOpen((value) => !value)}><ChevronRight className="disclosure-chevron" />{label}</button>
    <Presence open={open} variant="fold" id={id}>{children}</Presence>
  </div>;
}
