// Central UI state + derived helpers. Views read from here; app.js writes.

export const S = {
  config: null,
  // { modules[], courses[], sources[], removedSources[], multi }: modules
  // and courses of every enabled catalog; a module's `id` is
  // "<sourceId>:<moduleId>", a course's "<sourceId>:<courseId>" (its
  // `modules` lists module ids in order; a module's `courseId` points back).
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
  // studentId -> [{ id, sourceId, moduleId, catalogUrl, assignedAt, title, type, subject, course?: { id, title } }]
  // (all students for an admin, only their own for a student)
  assignments: {},
  // studentId -> [{ id (`<sourceId>:<courseId>`), sourceId, courseId, catalogUrl, followedAt, title, seen[] }]
  // Followed courses: their new modules get assigned automatically.
  follows: {},
  // Admin only: module key -> package state { state: 'ready'|'missing'|'downloading'|'failed', bytes?, done?, total?, error? }
  packages: {},
  // Admin only, Settings: { count, bytes, unusedCount, unusedBytes }
  pkgStorage: null,
  // The module player: { id, preview, content? } (content: load_module's result)
  player: null,
  // studentId -> moduleId -> { status: 'inProgress'|'submitted'|'completed', submittedAt, gradedAt, gradeNote, progress, bestScore, lastScore, attempts, timeSpentSecs, lastOpenedAt, completedAt, ... }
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

/** Courses of every enabled catalog; `id` is "<sourceId>:<courseId>". */
export const courses = () => S.catalog?.courses || [];
export const catalogCourse = (id) => courses().find((c) => c.id === id) || null;
/** A course's modules that are loaded, in course order. */
export const courseModules = (c) => (c?.modules || []).map(catalogModule).filter(Boolean);
/** Course key of an assignment (from its snapshot), or null. */
export const assignmentCourse = (a) => (a.course ? `${a.sourceId}:${a.course.id}` : null);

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

/** Whether a student follows a course (by course key). */
export const isFollowing = (studentId, courseId) => !!S.follows[studentId]?.some((f) => f.id === courseId);

/**
 * Where a student is with a printable: 'todo', 'handedIn' (waiting to be
 * graded), 'returned' (graded below the pass mark: try again) or 'done'.
 */
export function printableState(p) {
  if (p?.status === 'completed') return 'done';
  if (p?.status === 'submitted') return 'handedIn';
  if (p?.gradedAt) return 'returned';
  return 'todo';
}

/** Printables handed in and waiting to be graded: [{ studentId, id, at }], oldest first. */
export function needsGrading(studentIds) {
  const out = [];
  for (const sid of studentIds) {
    for (const [id, p] of Object.entries(S.progress[sid] || {})) {
      if (p.status === 'submitted') out.push({ studentId: sid, id, at: p.submittedAt || p.lastOpenedAt, title: p.title });
    }
  }
  return out.sort((a, b) => a.at - b.at);
}

/** Ids of the students a module is assigned to. */
export const assignedTo = (moduleId) => Object.keys(S.assignments).filter((sid) => S.assignments[sid].some((a) => a.id === moduleId));

/**
 * Split assignments into course groups ({ id, title, items } with items in
 * course order, groups in the order they first appear in `list`) and
 * modules that aren't in a course (`loose`, order kept).
 */
export function groupByCourse(list) {
  const groups = new Map();
  const loose = [];
  for (const a of list) {
    const k = assignmentCourse(a);
    if (!k) { loose.push(a); continue; }
    if (!groups.has(k)) groups.set(k, { id: k, title: catalogCourse(k)?.title || a.course.title, items: [] });
    groups.get(k).items.push(a);
  }
  for (const g of groups.values()) {
    const order = catalogCourse(g.id)?.modules || [];
    const at = (a) => (order.includes(a.id) ? order.indexOf(a.id) : order.length + a.assignedAt);
    g.items.sort((x, y) => at(x) - at(y));
  }
  return { courses: [...groups.values()], loose };
}

/**
 * How much of a course a student has: { assigned, done, total } counts over
 * the course's loaded modules.
 */
export function courseStatus(studentId, c) {
  const ids = c?.modules || [];
  const mine = new Set((S.assignments[studentId] || []).map((a) => a.id));
  return {
    total: ids.length,
    assigned: ids.filter((id) => mine.has(id)).length,
    done: ids.filter((id) => progressOf(studentId, id)?.status === 'completed').length,
  };
}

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
