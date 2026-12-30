import { useEffect, useState } from "react";
import { api } from "./api";
import type { DayLogView, InboxView } from "./api";
import { useData } from "./useData";
import type { Loadable } from "./useData";

// Browser-page scope, keyed by work day. Keep an in-flight edit across navigation until
// it succeeds or is replaced. A returning editor can also await the original refusal.
export interface PmEdit { text: string; done: Promise<void>; error?: string }
export const pmEdits = new Map<string, PmEdit>();

export interface DayLogData {
  log: Loadable<DayLogView>;
  items: Loadable<InboxView>;
  onDone: (v: DayLogView) => void;
}

// Today's day-log blocks (the PM update, questions, suggestions, the log, earlier days) share two reads, made at
// once (issue #142): the inbox (fast) and the day log (it rebuilds the log). An answer, Accept, or Dismiss returns
// the whole day log, which stands for each read until that read brings a newer answer (issue #847). Both reads start
// again at once, so an answer already on its way from before the POST is dropped and never replaces the reply.
export function useDayLog(): DayLogData {
  const q = useData(api.daylog, [], { live: true });
  const iq = useData(api.inboxItems, [], { live: true });
  const [override, setOverride] = useState<DayLogView | null>(null);
  const [itemsOverride, setItemsOverride] = useState<InboxView | null>(null);
  useEffect(() => setOverride(null), [q.data]);
  useEffect(() => setItemsOverride(null), [iq.data]);
  const { reload: reloadLog } = q;
  const { reload: reloadItems } = iq;
  return {
    log: { ...q, data: override ?? q.data },
    items: { ...iq, data: itemsOverride ?? iq.data },
    onDone: (v) => {
      setOverride(v);
      setItemsOverride({ inbox: v.inbox, groups: v.groups, expired: v.expired });
      reloadLog();
      reloadItems();
    },
  };
}
