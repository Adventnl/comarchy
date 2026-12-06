import type { Config } from '../shared/types/workspace';

export function activeWorkspace(config: Config) {
  return config.workspaces.find((workspace) => workspace.id === config.activeWorkspace)
    ?? config.workspaces.find((workspace) => workspace.repositories.length > 0)
    ?? config.workspaces[0];
}

export function recentRepositories(config: Config) {
  const repositories = config.workspaces.flatMap((workspace) => workspace.repositories).reverse()
    .filter((repo) => !repo.plainFolder)
    .sort((left, right) => (right.lastOpenedAt ?? 0) - (left.lastOpenedAt ?? 0));
  const unique = new Map<string, (typeof repositories)[number]>();
  for (const repo of repositories) {
    if (!unique.has(repo.path)) unique.set(repo.path, repo);
    if (unique.size === 3) break;
  }
  return [...unique.values()];
}

export function createWorkspaceSaver(persist: (config: Config) => Promise<Config | void>) {
  let pending = Promise.resolve();

  return (edit: (current: Config) => Config, read: () => Config | undefined, publish: (config: Config) => void) => {
    const task = pending.then(async () => {
      const current = read();
      if (!current) return;
      const next = edit(current);
      if (next === current) return;
      const committed = await persist(next);

      // A terminal can attach a conversation while the workspace write is in flight.
      const latest = read();
      if (committed && latest && latest.revision > committed.revision) return;
      const saved = committed ?? next;
      if (latest && latest !== current) {
        const sessions = new Map(latest.sessions.map((session) => [session.id, session]));
        publish({ ...saved, sessions: saved.sessions.map((session) => {
          const live = sessions.get(session.id);
          return live && live.cwd === session.cwd ? { ...session, threadId: live.threadId } : session;
        }) });
      } else {
        publish(saved);
      }
    });
    pending = task.then(() => undefined, () => undefined);
    return task;
  };
}
