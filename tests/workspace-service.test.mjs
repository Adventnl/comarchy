import assert from 'node:assert/strict';
import { test } from 'node:test';

import { activeWorkspace, createWorkspaceSaver, recentRepositories } from '../src/services/workspaceService.ts';

test('saved and legacy workspace selections resolve before the first interaction', () => {
  const empty = { id: 'default', repositories: [] };
  const populated = { id: 'projects', repositories: [{ path: '/projects/app' }] };
  const workspaces = [empty, populated];
  assert.equal(activeWorkspace({ activeWorkspace: 'default', workspaces }), empty);
  assert.equal(activeWorkspace({ activeWorkspace: 'projects', workspaces }), populated);
  assert.equal(activeWorkspace({ activeWorkspace: '', workspaces }), populated);
});

test('recent repositories are ordered, unique, limited to three, and include legacy entries', () => {
  const config = { workspaces: [
    { repositories: [
      { path: '/first-legacy' },
      { path: '/latest', lastOpenedAt: 30 },
      { path: '/second-legacy' },
    ] },
    { repositories: [
      { path: '/latest', lastOpenedAt: 10 },
      { path: '/middle', lastOpenedAt: 20 },
      { path: '/plain', lastOpenedAt: 40, plainFolder: true },
    ] },
  ] };
  assert.deepEqual(recentRepositories(config).map((repo) => repo.path), ['/latest', '/middle', '/second-legacy']);
  assert.deepEqual(recentRepositories({ workspaces: [] }), []);
});

test('failed writes leave committed state intact and the queue accepts the next edit', async () => {
  let current = { activeWorkspace: 'default', sidebarHidden: false, sessions: [] };
  const writes = [];
  const save = createWorkspaceSaver(async (config) => {
    writes.push(config);
    if (writes.length === 1) throw new Error('disk unavailable');
  });
  const edit = (update) => save(update, () => current, (next) => { current = next; });

  const failed = edit((config) => ({ ...config, activeWorkspace: 'new' }));
  const next = edit((config) => ({ ...config, sidebarHidden: true }));
  await assert.rejects(failed, /disk unavailable/);
  await next;
  assert.equal(writes.length, 2);
  assert.equal(current.activeWorkspace, 'default');
  assert.equal(current.sidebarHidden, true);
});

test('a conversation attachment that arrives during a write survives the update', async () => {
  let current = { sidebarHidden: false, sessions: [{ id: 'a', cwd: '/checkout', threadId: null }] };
  const started = Promise.withResolvers();
  const committed = Promise.withResolvers();
  const save = createWorkspaceSaver(async () => {
    started.resolve();
    await committed.promise;
  });
  const task = save((config) => ({ ...config, sidebarHidden: true }), () => current, (next) => { current = next; });

  await started.promise;
  assert.equal(current.sidebarHidden, false);
  current = { ...current, sessions: [{ ...current.sessions[0], threadId: 'attached' }] };
  committed.resolve();
  await task;

  assert.equal(current.sidebarHidden, true);
  assert.equal(current.sessions[0].threadId, 'attached');
});
