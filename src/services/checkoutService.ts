import { checkoutConnector } from '../connectors/checkoutConnector';

interface Subscriber {
  refresh: () => void;
  report: (error: string) => void;
}

interface Subscription {
  subscribers: Set<Subscriber>;
  close: Promise<() => Promise<void>>;
}

const subscriptions = new Map<string, Subscription>();

export function watchCheckout(cwd: string, refresh: () => void, report: Subscriber['report'], plain = false) {
  let subscription = subscriptions.get(cwd);
  if (!subscription) {
    const subscribers = new Set<Subscriber>();
    const close = (async () => {
      let watched: string | undefined;
      const unlisten = await checkoutConnector.onChange((path) => {
        if (path === watched) subscribers.forEach((subscriber) => subscriber.refresh());
      });
      try {
        const path = await checkoutConnector.watch(cwd, plain);
        watched = path;
        subscribers.forEach((subscriber) => subscriber.refresh());
        return async () => {
          unlisten();
          await checkoutConnector.unwatch(path);
        };
      } catch (error) {
        unlisten();
        throw error;
      }
    })();
    subscription = { subscribers, close };
    subscriptions.set(cwd, subscription);
  }

  const active = subscription;
  const subscriber = { refresh, report };
  active.subscribers.add(subscriber);
  void active.close.catch((reason: unknown) => {
    if (subscriptions.get(cwd) === active) subscriptions.delete(cwd);
    if (active.subscribers.has(subscriber)) report('Automatic refresh failed. Refresh manually. ' + String(reason));
  });

  return () => {
    active.subscribers.delete(subscriber);
    if (active.subscribers.size === 0 && subscriptions.get(cwd) === active) {
      subscriptions.delete(cwd);
      void active.close.then((close) => close().catch((reason: unknown) => {
        console.error('Could not stop checkout watcher.', reason);
      }), () => undefined);
    }
  };
}
