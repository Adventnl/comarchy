import type { Config } from '../shared/types/workspace';

export function createWorkspaceSaver(persist: (config: Config) => Promise<void>) {
  let pending = Promise.resolve();

  return (edit: (current: Config) => Config, read: () => Config | undefined, publish: (config: Config) => void) => {
    const task = pending.then(async () => {
      const current = read();
      if (!current) return;
      const next = edit(current);
      if (next === current) return;
      await persist(next);

      // A terminal can attach a conversation while the workspace write is in flight.
      const latest = read();
      if (latest && latest !== current) {
        const sessions = new Map(latest.sessions.map((session) => [session.id, session]));
        publish({ ...next, sessions: next.sessions.map((session) => {
          const live = sessions.get(session.id);
          return live && live.cwd === session.cwd ? { ...session, threadId: live.threadId } : session;
        }) });
      } else {
        publish(next);
      }
    });
    pending = task.then(() => undefined, () => undefined);
    return task;
  };
}
