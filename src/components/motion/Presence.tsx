import { createContext, useCallback, useLayoutEffect, useRef, useState, type ComponentPropsWithoutRef, type RefObject } from 'react';

export const PresenceOpen = createContext(true);

export function Presence({ open, variant, children, className, elementRef, ...props }: ComponentPropsWithoutRef<'div'> & {
  open: boolean;
  variant: 'fold' | 'popover' | 'dialog' | 'pane';
  elementRef?: RefObject<HTMLDivElement | null>;
}) {
  const [retained, setRetained] = useState(open);
  const target = useRef<HTMLDivElement>(null);
  const previousContent = useRef(children);
  const attach = useCallback((node: HTMLDivElement | null) => {
    target.current = node;
    if (elementRef) elementRef.current = node;
  }, [elementRef]);

  useLayoutEffect(() => {
    if (open) previousContent.current = children;
    else if (!retained) previousContent.current = null;
  }, [children, open, retained]);

  useLayoutEffect(() => {
    const node = target.current;
    if (!node) return;
    const animated = variant === 'dialog' ? node.querySelector('dialog') ?? node : node;
    // Commit the closed styles before starting the transition, including on older WebKit.
    animated.getBoundingClientRect();
    node.dataset.present = String(open);
    if (open) {
      setRetained(true);
      return;
    }
    animated.getBoundingClientRect();
    const animations = animated.getAnimations?.() ?? [];
    let current = true;
    const finish = () => { if (current) setRetained(false); };
    if (animations.length) void Promise.allSettled(animations.map((animation) => animation.finished)).then(finish);
    else finish();
    return () => { current = false; };
  }, [open, variant]);

  if (!open && !retained) return null;
  const content = open ? children : previousContent.current;
  return <div {...props} ref={attach} inert={!open && variant !== 'dialog'}
    className={['motion-' + variant, className].filter(Boolean).join(' ')}>
    {variant === 'dialog' ? <PresenceOpen.Provider value={open}>{content}</PresenceOpen.Provider>
      : variant === 'fold' || variant === 'pane' ? <div className="motion-content">{content}</div>
      : content}
  </div>;
}
