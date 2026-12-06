import { Component, createRef, type ReactNode } from 'react';

const settle = 'cubic-bezier(.18, 1, .28, 1)';
const reducedMotion = '(prefers-reduced-motion: reduce)';

type Snapshot = Map<string, { rect: DOMRect; image?: HTMLElement; clip?: DOMRect }>;

interface Props {
  children: ReactNode;
  revision: string;
  visible: ReadonlySet<string>;
  direct: boolean;
  minHeight?: number;
  surface: { current: HTMLDivElement | null };
}

export class PanelMotion extends Component<Props, object, Snapshot | null> {
  private readonly root = createRef<HTMLDivElement>();
  private readonly motion = matchMedia(reducedMotion);
  private readonly moving = new Map<HTMLElement, Animation>();
  private readonly leaving = new Map<string, Animation>();

  private pieces(): Array<[string, HTMLElement]> {
    return Array.from(this.root.current?.children ?? []).flatMap((element) => {
      if (!(element instanceof HTMLElement) || element.hidden) return [];
      const id = element.dataset.panel ?? element.dataset.gridChrome;
      return id ? [[id, element]] : [];
    });
  }

  private stop = () => {
    for (const animation of this.moving.values()) animation.cancel();
    for (const animation of this.leaving.values()) animation.cancel();
  };

  componentDidMount() {
    this.props.surface.current = this.root.current;
    this.motion.addEventListener('change', this.stop);
    if (!this.motion.matches) this.pieces().filter(([, node]) => node.dataset.panel)
      .forEach(([, node], index) => this.enter(node, index));
  }

  componentWillUnmount() {
    this.motion.removeEventListener('change', this.stop);
    this.stop();
    this.props.surface.current = null;
  }

  getSnapshotBeforeUpdate(previous: Props): Snapshot | null {
    if (previous.revision === this.props.revision || this.props.direct || this.motion.matches) return null;
    const snapshot: Snapshot = new Map();
    const viewport = this.root.current?.parentElement?.getBoundingClientRect();
    for (const [id, node] of this.pieces()) {
      const rect = node.getBoundingClientRect();
      if (!rect.width || !rect.height) continue;
      const leaving = node.dataset.panel && !this.props.visible.has(id) && viewport
        && rect.bottom > viewport.top && rect.top < viewport.bottom
        && rect.right > viewport.left && rect.left < viewport.right;
      const image = leaving ? node.cloneNode(true) as HTMLElement : undefined;
      if (image) {
        image.querySelectorAll('[id]').forEach((element) => element.removeAttribute('id'));
        const originals = node.querySelectorAll('canvas');
        image.querySelectorAll('canvas').forEach((canvas, index) => {
          const original = originals[index];
          if (original?.width && original.height) canvas.getContext('2d')?.drawImage(original, 0, 0);
        });
      }
      snapshot.set(id, { rect, image, clip: viewport });
    }
    return snapshot;
  }

  componentDidUpdate(previous: Props, _state: object, snapshot: Snapshot | null) {
    if (this.props.direct) {
      if (!previous.direct) this.stop();
      return;
    }
    if (!snapshot) return;
    const pieces = this.pieces();
    for (const [id, node] of pieces) {
      this.leaving.get(id)?.cancel();
      this.moving.get(node)?.cancel();
      const content = this.content(node);
      if (content) this.moving.get(content)?.cancel();
    }
    // Read all final layout boxes together before applying any transforms.
    const targets = pieces.map(([id, node]) => ({ id, node, rect: node.getBoundingClientRect() }));
    let incoming = 0;
    for (const { id, node, rect } of targets) {
      if (!rect.width || !rect.height) continue;
      const first = snapshot.get(id)?.rect;
      if (!first) {
        if (node.dataset.panel) this.enter(node, incoming++);
        else if (node.classList.contains('repo-outline')) this.play(node, [{ opacity: 0 }, { opacity: 1 }],
          { duration: 230, easing: settle });
        continue;
      }
      const dx = first.left - rect.left;
      const dy = first.top - rect.top;
      if (Math.max(Math.abs(dx), Math.abs(dy), Math.abs(first.width - rect.width), Math.abs(first.height - rect.height)) < 1) continue;
      const scaleX = first.width / rect.width;
      const scaleY = first.height / rect.height;
      const timing = { duration: 420, easing: settle };
      this.play(node, [
        { transform: `translate3d(${dx}px, ${dy}px, 0) scale(${scaleX}, ${scaleY})`, transformOrigin: '0 0' },
        { transform: 'translate3d(0, 0, 0) scale(1)', transformOrigin: '0 0' },
      ], timing);
      const content = this.content(node);
      if (content && Math.max(Math.abs(scaleX - 1), Math.abs(scaleY - 1)) > .015) {
        // The frame resizes while terminal glyphs and controls keep their proportions.
        const keys = Array.from({ length: 25 }, (_, index) => {
          const remaining = 1 - index / 24;
          const x = 1 / (1 + (scaleX - 1) * remaining);
          const y = 1 / (1 + (scaleY - 1) * remaining);
          return { transform: `scale(${x}, ${y})`, transformOrigin: '0 0' };
        });
        this.play(content, keys, timing);
      }
    }
    for (const [id, entry] of snapshot) {
      if (entry.image && entry.clip) this.exit(id, entry.image, entry.rect, entry.clip);
    }
  }

  private content(node: HTMLElement) {
    const content = node.dataset.panel && node.firstElementChild?.firstElementChild;
    return content instanceof HTMLElement ? content : null;
  }

  private play(node: HTMLElement, frames: Keyframe[], options: KeyframeAnimationOptions) {
    const animation = node.animate(frames, options);
    this.moving.set(node, animation);
    const clean = () => {
      if (this.moving.get(node) === animation) {
        this.moving.delete(node);
        delete node.dataset.panelEntering;
      }
    };
    animation.onfinish = clean;
    animation.oncancel = clean;
  }

  private enter(node: HTMLElement, index: number) {
    node.dataset.panelEntering = '';
    this.play(node, [
      { transform: 'perspective(1100px) translate3d(19px, 20px, -80px) scale(.92) rotateX(8deg) rotateY(-5deg)',
        clipPath: 'inset(6% 11% 15% 4% round 12px)', opacity: .35, offset: 0 },
      { transform: 'perspective(1100px) translate3d(0, -2px, 0) scale(1.006) rotateX(-.5deg) rotateY(0)',
        clipPath: 'inset(0 0 0 0 round 7px)', opacity: 1, offset: .76 },
      { transform: 'perspective(1100px) translate3d(0, 0, 0) scale(1) rotateX(0) rotateY(0)',
        clipPath: 'inset(0 0 0 0 round 7px)', opacity: 1, offset: 1 },
    ], { duration: 510, delay: Math.min(index, 3) * 32, easing: settle, fill: 'backwards' });
  }

  private exit(id: string, image: HTMLElement, rect: DOMRect, clip: DOMRect) {
    this.leaving.get(id)?.cancel();
    const layer = document.createElement('div');
    layer.className = 'panel-exit-layer';
    layer.inert = true;
    layer.setAttribute('aria-hidden', 'true');
    layer.style.clipPath = `inset(${clip.top}px ${innerWidth - clip.right}px ${innerHeight - clip.bottom}px ${clip.left}px)`;
    delete image.dataset.panel;
    delete image.dataset.panelEntering;
    Object.assign(image.style, { inset: 'auto', top: `${rect.top}px`, left: `${rect.left}px`,
      width: `${rect.width}px`, height: `${rect.height}px` });
    layer.append(image);
    document.body.append(layer);
    const animation = image.animate([
      { transform: 'perspective(950px) translate3d(0, 0, 0) rotateX(0)', opacity: 1 },
      { transform: 'perspective(950px) translate3d(-12px, 18px, -70px) rotateX(-8deg)', opacity: 0 },
    ], { duration: 220, easing: 'cubic-bezier(.38, 0, .75, .42)', fill: 'forwards' });
    this.leaving.set(id, animation);
    const clean = () => {
      layer.remove();
      if (this.leaving.get(id) === animation) this.leaving.delete(id);
    };
    animation.onfinish = clean;
    animation.oncancel = clean;
  }

  render() {
    return <div ref={this.root} className="panel-grid" style={{ minHeight: this.props.minHeight }}>{this.props.children}</div>;
  }
}
