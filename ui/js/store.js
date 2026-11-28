// Central UI state + derived helpers. Views read from here; app.js writes.

export const S = {
  config: null,
  // { modules[], sources[], removedSources[], multi }: modules of
  // every enabled catalog; a module's `id` is "<sourceId>:<moduleId>".
  catalog: null,
  catalogLoading: true,
  catalogError: null,
  settings: null, // { autoUpdateLauncher, syncEndpoint? }
  sync: null, // progress sharing: { endpoint, pending, lastAttempt, lastSuccess, lastError }
  news: [],
  newsLoading: false,
  newsError: null,
  route: { name: 'dashboard', id: null },
  modType: 'all', // Modules page filters
  modSubject: 'all',
  menuOpen: null,
  launcherUpdate: null, // selfupdate::Status from the backend
  // { setupComplete, students[{ id, alias, firstName, hasPin }], adminLockMinutes }
  profiles: null,
  session: { kind: 'none' }, // { kind: 'none' | 'student' | 'admin', id? }
  // studentId -> [{ id, sourceId, moduleId, catalogUrl, assignedAt, title, type, subject }]
  // (all students for an admin, only their own for a student)
  assignments: {},
  // The module player: { id, preview, content? } (content: load_module's result)
  player: null,
  // studentId -> moduleId -> { status: 'inProgress'|'completed', progress, bestScore, lastScore, attempts, timeSpentSecs, lastOpenedAt, completedAt, ... }
  progress: {},
  dashStudent: 'all', // Dashboard filter: 'all' or a student id
  dashOpen: new Set(), // expanded student cards
  // First-run onboarding form (kept here so re-renders don't lose input).
  onboard: { step: 0, password: '', confirm: '', students: [{ alias: '', firstName: '' }], error: '', busy: false },
};

export const isAdmin = () => S.session.kind === 'admin';

// ---- modules & catalogs (sources)

/** Modules of every enabled catalog; `id` is "<sourceId>:<moduleId>". */
export const modules = () => S.catalog?.modules || [];
export const catalogModule = (id) => modules().find((m) => m.id === id) || null;

export const sources = () => S.catalog?.sources || [];
export const source = (sid) => sources().find((s) => s.id === sid) || null;
/** The catalog a module (or module key) comes from. */
export const sourceOf = (id) => source(id?.sourceId || String(id).split(':')[0]);
/** Name of a catalog, including ones the admin removed. */
export function sourceName(sid) {
  return source(sid)?.name || S.catalog?.removedSources?.find((r) => r.id === sid)?.name || 'an unknown catalog';
}
/** More than one catalog: show where modules come from. */
export const multi = () => !!S.catalog?.multi;

// ---- assignments & progress

/** A student's assignments, newest first. */
export const assignmentsOf = (studentId) => [...(S.assignments[studentId] || [])].sort((a, b) => b.assignedAt - a.assignedAt);
/** A student's progress on a module, or null if they haven't opened it. */
export const progressOf = (studentId, moduleId) => S.progress[studentId]?.[moduleId] || null;

/** Ids of the students a module is assigned to. */
export const assignedTo = (moduleId) => Object.keys(S.assignments).filter((sid) => S.assignments[sid].some((a) => a.id === moduleId));

/** Why an assigned module isn't in the loaded catalogs, or null if it is. */
export function unavailableReason(a) {
  if (catalogModule(a.id)) return null;
  const src = source(a.sourceId);
  if (!S.catalog) return 'Catalogs are still loading';
  if (!src) return 'Its catalog was removed';
  if (!src.enabled) return 'Its catalog is turned off';
  if (!src.loaded) return "Its catalog can't be reached";
  return 'It was removed from its catalog';
}
