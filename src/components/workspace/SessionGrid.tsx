import { useRef, useState } from 'react';
import type { CSSProperties, KeyboardEvent as ReactKeyboardEvent, PointerEvent as ReactPointerEvent, ReactNode } from 'react';
import { PanelMotion } from './PanelMotion';

export interface GridItem {
  id: string;
  group: string;
  visible: boolean;
  active: boolean;
  content: ReactNode;
}

export function terminalRows(count: number, width: number, layout: 'wide' | 'tall') {
  if (count <= 1) return [1];
  if (width < 590) return Array.from({ length: count }, () => 1);
  if (count === 2) return [2];
  if (count === 4) return [2, 2];
  if (layout === 'tall' || width < 910) {
    return Array.from({ length: Math.ceil(count / 2) }, (_, row) => Math.min(2, count - row * 2));
  }
  const rows = Math.ceil(count / 3);
  return Array.from({ length: rows }, (_, row) => Math.ceil((count - row) / rows));
}

function positions(weights: number[]) {
  const total = weights.reduce((sum, weight) => sum + weight, 0);
  let offset = 0;
  return weights.map((weight) => {
    const start = offset / total * 100;
    offset += weight;
    return [start, weight / total * 100] as const;
  });
}

function weightsFor(split: Record<string, number[]>, key: string, count: number) {
  const saved = split[key];
  return saved?.length === count && saved.every((weight) => weight > 0 && Number.isFinite(weight))
    ? saved
    : Array.from({ length: count }, () => 1);
}

export function Grid({ items, layout, width, maximized, tabId, tabBrowser, browserOpen, split, sidebarHidden, hasError, onSplit }: {
  items: GridItem[];
  layout: 'wide' | 'tall';
  width: number;
  maximized: string | null;
  tabId?: string;
  tabBrowser?: ReactNode;
  browserOpen?: boolean;
  split: Record<string, number[]>;
  sidebarHidden: boolean;
  hasError: boolean;
  onSplit: (key: string, value: number[]) => Promise<void>;
}) {
  const surface = useRef<HTMLDivElement>(null);
  const [dragged, setDragged] = useState<{ key: string; value: number[] } | null>(null);
  const [pendingSplits, setPendingSplits] = useState<Record<string, { value: number[] }>>({});
  const visible = items.filter((item) => item.visible);
  const expanded = tabId ?? maximized;
  const rows = terminalRows(visible.length, width, layout);
  const topology = rows.join('-');
  const topKey = topology + ':height';
  const sizes = (key: string, count: number) => dragged?.key === key ? dragged.value
    : pendingSplits[key]?.value ?? weightsFor(split, key, count);
  const rowWeights = sizes(topKey, rows.length);
  const rowPositions = positions(rowWeights);
  let itemIndex = 0;
  const geometry = new Map<string, CSSProperties>();
  const groupSizes = new Map<string, number>();
  for (const item of visible) groupSizes.set(item.group, (groupSizes.get(item.group) ?? 0) + 1);
  const outlines: Array<{ group: string; key: string; top: number; left: number; width: number; height: number }> = [];

  function saveSplit(key: string, value: number[]) {
    const pending = { value };
    setPendingSplits((previous) => ({ ...previous, [key]: pending }));
    const settle = () => setPendingSplits((previous) => {
      if (previous[key] !== pending) return previous;
      const next = { ...previous };
      delete next[key];
      return next;
    });
    void onSplit(key, value).then(settle, settle);
  }

  function resizeDivider(key: string, values: number[], index: number, horizontal: boolean) {
    const label = horizontal ? 'Resize columns' : 'Resize rows';
    const total = values.reduce((sum, value) => sum + value, 0);
    const value = Math.round(values.slice(0, index + 1).reduce((sum, weight) => sum + weight, 0) / total * 100);
    const moveDivider = (pixels: number) => {
      const extent = horizontal ? surface.current?.clientWidth : surface.current?.clientHeight;
      if (!extent) return values;
      const scale = total / extent;
      const first = values[index]!;
      const combined = first + values[index + 1]!;
      const floor = Math.min((horizontal ? 180 : 108) * scale, combined * .44);
      const size = Math.min(combined - floor, Math.max(floor, first + pixels * scale));
      return values.map((weight, slot) => {
        if (slot === index) return size;
        if (slot === index + 1) return combined - size;
        return weight;
      });
    };
    return {
      title: label,
      role: 'separator',
      tabIndex: 0,
      'aria-label': label,
      'aria-orientation': horizontal ? 'vertical' as const : 'horizontal' as const,
      'aria-valuenow': value,
      onKeyDown: (event: ReactKeyboardEvent<HTMLDivElement>) => {
        const keys = horizontal ? ['ArrowLeft', 'ArrowRight'] : ['ArrowUp', 'ArrowDown'];
        const direction = keys.indexOf(event.key);
        if (direction === -1 || event.repeat) return;
        event.preventDefault();
        saveSplit(key, moveDivider(direction === 0 ? -24 : 24));
      },
      onPointerDown: (event: ReactPointerEvent<HTMLDivElement>) => {
        if (!event.isPrimary || event.button !== 0) return;
        event.preventDefault();
        const target = event.currentTarget;
        const pointer = event.pointerId;
        target.setPointerCapture(pointer);
        setDragged({ key, value: values });
        const start = horizontal ? event.clientX : event.clientY;
        let next = values;
        const move = (movement: PointerEvent) => {
          if (movement.pointerId !== pointer) return;
          next = moveDivider((horizontal ? movement.clientX : movement.clientY) - start);
          setDragged({ key, value: next });
        };
        const end = (movement: PointerEvent) => {
          if (movement.pointerId !== pointer) return;
          target.removeEventListener('pointermove', move);
          target.removeEventListener('pointerup', end);
          target.removeEventListener('pointercancel', end);
          target.removeEventListener('lostpointercapture', end);
          setDragged(null);
          if (movement.type === 'pointerup' && next !== values) saveSplit(key, next);
        };
        target.addEventListener('pointermove', move);
        target.addEventListener('pointerup', end);
        target.addEventListener('pointercancel', end);
        target.addEventListener('lostpointercapture', end);
      },
    };
  }

  const dividers = rows.flatMap((count, row) => {
    const [top, height] = rowPositions[row]!;
    const key = topology + ':' + row;
    const values = sizes(key, count);
    const columns = positions(values);
    let segment: { group: string; left: number } | undefined;
    columns.forEach(([left, columnWidth], column) => {
      const item = visible[itemIndex++];
      if (!item) return;
      const grouped = (groupSizes.get(item.group) ?? 0) > 1;
      geometry.set(item.id, {
        top: top + '%', left: left + '%', width: columnWidth + '%', height: height + '%',
        padding: grouped ? 5 : undefined,
      });
      if (!grouped) return;
      if (segment?.group !== item.group) segment = { group: item.group, left };
      if (column === columns.length - 1 || visible[itemIndex]?.group !== item.group) {
        const segmentLeft = segment.left;
        const segmentWidth = left + columnWidth - segmentLeft;
        const above = outlines.find((outline) => outline.group === item.group
          && Math.abs(outline.top + outline.height - top) < 0.001
          && Math.abs(outline.left - segmentLeft) < 0.001
          && Math.abs(outline.width - segmentWidth) < 0.001);
        if (above) above.height += height;
        else outlines.push({ group: item.group, key: item.id, top, left: segmentLeft, width: segmentWidth, height });
      }
    });
    return columns.slice(1).map(([left], index) => (
      <div className="divider divider-x" key={key + ':' + index} data-grid-chrome={'divider:' + key + ':' + index} style={{ top: top + '%', height: height + '%', left: left + '%' }}
        {...resizeDivider(key, values, index, true)} />
    ));
  });
  rowPositions.slice(1).forEach(([top], index) => dividers.push(
    <div className="divider divider-y" key={topKey + ':' + index} data-grid-chrome={'divider:' + topKey + ':' + index} style={{ top: top + '%' }}
      {...resizeDivider(topKey, rowWeights, index, false)} />,
  ));

  const narrow = !expanded && visible.length > 1;
  const shown = expanded ? new Set([expanded]) : new Set(geometry.keys());
  const revision = JSON.stringify([sidebarHidden, hasError, expanded, [...geometry]]);
  return <div className="grid-scroll" data-empty={!visible.length || undefined}>
    <PanelMotion surface={surface} visible={shown} revision={revision} direct={!!dragged || !!tabId} minHeight={narrow ? rows.length * 180 : undefined}>
      {!expanded && outlines.map(({ key, top, left, width, height }) =>
        <div key={key} className="repo-outline" data-grid-chrome={'outline:' + key} aria-hidden="true" style={{
          top: top + '%', left: left + '%', width: width + '%', height: height + '%',
        }} />)}
      {items.map(({ id, content, active }) => (
        <div key={id} className="panel-slot" data-panel={id} data-panel-active={active || undefined} hidden={!shown.has(id)}
          id={'workspace-session-' + id} role={tabId ? 'tabpanel' : undefined}
          aria-labelledby={tabId ? 'workspace-tab-' + id : undefined}
          style={expanded === id ? { inset: 0 } : geometry.get(id)}>
          <div className={'panel-frame' + (tabId === id ? ' browser-split' : '')}
            data-browser={tabId === id && browserOpen || undefined}>
            {content}
            {tabId === id && tabBrowser}
          </div>
        </div>
      ))}
      {!expanded && dividers}
    </PanelMotion>
  </div>;
}
