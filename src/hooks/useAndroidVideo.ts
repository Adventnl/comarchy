import { useEffect, useState, type RefObject } from 'react';
import { androidPreviewConnector } from '../connectors/androidPreviewConnector';

function nalUnits(bytes: Uint8Array) {
  const units: Uint8Array[] = [];
  let start = -1;
  for (let i = 2; i < bytes.length; i++) {
    if (bytes[i] !== 1 || bytes[i - 1] !== 0 || bytes[i - 2] !== 0) continue;
    const prefix = i > 2 && bytes[i - 3] === 0 ? i - 3 : i - 2;
    if (start >= 0 && prefix > start) units.push(bytes.subarray(start, prefix));
    start = i + 1;
  }
  if (start >= 0 && start < bytes.length) units.push(bytes.subarray(start));
  return units;
}

// WKWebView's H.264 decoder expects length-prefixed NAL units and an AVC configuration record.
function avcConfig(sps: Uint8Array, pps: Uint8Array) {
  const description = new Uint8Array(11 + sps.length + pps.length);
  const data = new DataView(description.buffer);
  const profile = [...sps.subarray(1, 4)];
  description.set([1, ...profile, 0xff, 0xe1]);
  data.setUint16(6, sps.length);
  description.set(sps, 8);
  description[8 + sps.length] = 1;
  data.setUint16(9 + sps.length, pps.length);
  description.set(pps, 11 + sps.length);
  const codec = 'avc1.' + profile.map((byte) => byte.toString(16).padStart(2, '0')).join('');
  return { codec, description, optimizeForLatency: true, hardwareAcceleration: 'prefer-hardware' } satisfies VideoDecoderConfig;
}

export function useAndroidVideo(id: string, token: string, canvas: RefObject<HTMLCanvasElement | null>, attempt: number) {
  const [size, setSize] = useState<{ width: number; height: number }>();
  const [error, setError] = useState('');
  useEffect(() => {
    const element = canvas.current;
    const context = element?.getContext('2d', { alpha: false, desynchronized: true });
    if (!element || !context || typeof VideoDecoder === 'undefined') {
      setError('Live video requires a system webview with WebCodecs support.');
      return;
    }
    let mounted = true;
    let frame: VideoFrame | undefined;
    let raf = 0;
    let configured = '';
    let waitForKey = true;
    const subscription = crypto.randomUUID();
    let firstFrame: number;
    const fail = (reason: unknown) => {
      if (!mounted) return;
      window.clearTimeout(firstFrame);
      setError('Android video disconnected. ' + String(reason));
      void androidPreviewConnector.unsubscribe(id, subscription).catch(() => {});
    };
    setError('');
    setSize(undefined);
    const decoder = new VideoDecoder({
      output: (next) => {
        if (!mounted) { next.close(); return; }
        window.clearTimeout(firstFrame);
        frame?.close();
        frame = next;
        if (raf) return;
        raf = requestAnimationFrame(() => {
          raf = 0;
          const current = frame;
          frame = undefined;
          if (!current) return;
          const { displayWidth: width, displayHeight: height } = current;
          if (element.width !== width || element.height !== height) {
            element.width = width;
            element.height = height;
            setSize({ width, height });
          }
          context.drawImage(current, 0, 0, width, height);
          current.close();
        });
      },
      error: fail,
    });
    element.width = 0;
    element.height = 0;
    firstFrame = window.setTimeout(() => fail('No video received.'), 8000);
    const opening = androidPreviewConnector.subscribe(id, token, subscription, (packet) => {
      if (!mounted || decoder.state === 'closed') return;
      const header = new DataView(packet);
      const sequence = header.getUint32(0);
      if (sequence % 4 === 0) void androidPreviewConnector.acknowledge(id, subscription, sequence).catch(() => {});
      const key = header.getUint8(4) === 1;
      if (decoder.decodeQueueSize > 12 && !key) {
        waitForKey = true;
        return;
      }
      if (waitForKey && !key) return;
      try {
        const units = nalUnits(new Uint8Array(packet, 13));
        if (key) {
          const sps = units.find((unit) => ((unit[0] ?? 0) & 31) === 7);
          const pps = units.find((unit) => ((unit[0] ?? 0) & 31) === 8);
          if (!sps || sps.length < 4 || !pps) return;
          const config = avcConfig(sps, pps);
          const signature = config.description.join(',');
          if (signature !== configured || waitForKey) {
            decoder.reset();
            decoder.configure(config);
            configured = signature;
          }
        }
        const samples = units.filter((unit) => ((unit[0] ?? 0) & 31) !== 7 && ((unit[0] ?? 0) & 31) !== 8);
        const data = new Uint8Array(samples.reduce((size, unit) => size + 4 + unit.length, 0));
        const view = new DataView(data.buffer);
        let offset = 0;
        for (const unit of samples) {
          view.setUint32(offset, unit.length);
          data.set(unit, offset + 4);
          offset += 4 + unit.length;
        }
        if (!data.length) return;
        decoder.decode(new EncodedVideoChunk({ type: key ? 'key' : 'delta', timestamp: Number(header.getBigUint64(5)), data }));
        waitForKey = false;
      } catch (reason) {
        fail(reason);
      }
    });
    void opening.catch(fail);
    return () => {
      mounted = false;
      window.clearTimeout(firstFrame);
      cancelAnimationFrame(raf);
      frame?.close();
      if (decoder.state !== 'closed') decoder.close();
      void opening.finally(() => androidPreviewConnector.unsubscribe(id, subscription)).catch(() => {});
    };
  }, [id, token, canvas, attempt]);
  return { size, error };
}
