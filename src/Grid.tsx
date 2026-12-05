import { useRef, useState } from 'react';
import type { CSSProperties, PointerEvent as ReactPointerEvent, ReactNode } from 'react';

export interface GridItem {
  id: string;
  group: string;
  visible: boolean;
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
  return count <= 3 ? [3] : [3, count - 3];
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

export function Grid({ items, layout, width, maximized, split, onSplit, onReorder }: {
  items: GridItem[];
  layout: 'wide' | 'tall';
  width: number;
  maximized: string | null;
  split: Record<string, number[]>;
  onSplit: (key: string, value: number[]) => void;
  onReorder: (source: string, target: string) => void;
}) {
  const surface = useRef<HTMLDivElement>(null);
  const [dragged, setDragged] = useState<{ key: string; value: number[] } | null>(null);
  const visible = items.filter((item) => item.visible);
  const rows = terminalRows(visible.length, width, layout);
  const topology = rows.join('-');
  const topKey = topology + ':height';
  const sizes = (key: string, count: number) => dragged?.key === key ? dragged.value : weightsFor(split, key, count);
  const rowWeights = sizes(topKey, rows.length);
  const rowPositions = positions(rowWeights);
  let itemIndex = 0;
  const geometry = new Map<string, CSSProperties>();
  const groupSizes = new Map<string, number>();
  for (const item of visible) groupSizes.set(item.group, (groupSizes.get(item.group) ?? 0) + 1);
  const outlines: Array<{ group: string; key: string; top: number; left: number; width: number; height: number }> = [];

  function resize(event: ReactPointerEvent<HTMLDivElement>, key: string, values: number[], index: number, horizontal: boolean) {
    const box = surface.current?.getBoundingClientRect();
    if (!box) return;
    event.preventDefault();
    const target = event.currentTarget;
    target.setPointerCapture(event.pointerId);
    const start = horizontal ? event.clientX : event.clientY;
    const extent = horizontal ? box.width : box.height;
    const scale = values.reduce((sum, value) => sum + value, 0) / extent;
    const first = values[index]!;
    const second = values[index + 1]!;
    const floor = Math.min((horizontal ? 180 : 108) * scale, (first + second) * .44);
    let next = values;
    const move = (movement: PointerEvent) => {
      const delta = ((horizontal ? movement.clientX : movement.clientY) - start) * scale;
      const size = Math.min(first + second - floor, Math.max(floor, first + delta));
      next = values.map((value, slot) => slot === index ? size : slot === index + 1 ? first + second - size : value);
      setDragged({ key, value: next });
    };
    const end = (movement: PointerEvent) => {
      target.removeEventListener('pointermove', move);
      target.removeEventListener('pointerup', end);
      target.removeEventListener('pointercancel', end);
      setDragged(null);
      if (movement.type === 'pointerup') onSplit(key, next);
    };
    target.addEventListener('pointermove', move);
    target.addEventListener('pointerup', end);
    target.addEventListener('pointercancel', end);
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
      <div className="divider divider-x" key={key + ':' + index} title="Resize columns" role="separator"
        aria-orientation="vertical" style={{ top: top + '%', height: height + '%', left: left + '%' }}
        onPointerDown={(event) => resize(event, key, values, index, true)} />
    ));
  });
  rowPositions.slice(1).forEach(([top], index) => dividers.push(
    <div className="divider divider-y" key={topKey + ':' + index} title="Resize rows" role="separator"
      aria-orientation="horizontal" style={{ top: top + '%' }}
      onPointerDown={(event) => resize(event, topKey, rowWeights, index, false)} />,
  ));

  const narrow = !maximized && visible.length > 1;
  return <div className="grid-scroll">
    <div ref={surface} className="panel-grid" style={{ minHeight: narrow ? rows.length * 180 : undefined }}>
      {!maximized && outlines.map(({ key, top, left, width, height }) =>
        <div key={key} className="repo-outline" aria-hidden="true" style={{
          top: top + '%', left: left + '%', width: width + '%', height: height + '%',
        }} />)}
      {items.map(({ id, content }) => (
        <div key={id} className="panel-slot" hidden={!geometry.has(id) || (!!maximized && maximized !== id)}
          style={maximized === id ? { inset: 0 } : geometry.get(id)}
          onDragOver={(event) => { if (event.dataTransfer.types.includes('application/x-comarchy-session')) event.preventDefault(); }}
          onDrop={(event) => {
            const source = event.dataTransfer.getData('application/x-comarchy-session');
            if (source && source !== id) { event.preventDefault(); onReorder(source, id); }
          }}>
          {content}
        </div>
      ))}
      {!maximized && dividers}
    </div>
  </div>;
}
