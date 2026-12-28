// Read-only walks over many pages take most of the browser stories' time. A few browser pages walk them at once
// (#3056). Use this only for work that changes nothing on the seeded server.
export const LANES = 3;

/** Run `work` for every item, `width` at a time. Results keep the order of `items`. After a failure no new item
 *  starts; the items under way finish first, so the caller closes its contexts with nothing still running. */
export async function inLanes<T, R>(items: readonly T[], width: number, work: (item: T, lane: number) => Promise<R>): Promise<R[]> {
  const results = new Array<R>(items.length);
  const errors: unknown[] = [];
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(width, items.length) }, async (_, lane) => {
    while (!errors.length && next < items.length) {
      const i = next++;
      try {
        results[i] = await work(items[i], lane);
      } catch (error) {
        errors.push(error);
      }
    }
  }));
  if (errors.length === 1) throw errors[0];
  if (errors.length > 1) throw new AggregateError(errors, `${errors.length} lanes failed: ${errors.map(String).join("; ")}`);
  return results;
}
