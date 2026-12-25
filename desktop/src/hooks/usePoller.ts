import { useEffect } from "react";
import { useDataStore } from "@/stores/data";

/** Drives the two refresh cadences: fast (1s) for live counters + host stats,
 *  slow (5s) for inventory/topology. Runs once at the app root. */
export function usePoller() {
  const refreshFast = useDataStore((s) => s.refreshFast);
  const refreshSlow = useDataStore((s) => s.refreshSlow);

  useEffect(() => {
    let mounted = true;
    const kick = async () => {
      await refreshSlow();
      await refreshFast();
    };
    kick();
    const fast = setInterval(() => mounted && refreshFast(), 1000);
    const slow = setInterval(() => mounted && refreshSlow(), 5000);
    return () => {
      mounted = false;
      clearInterval(fast);
      clearInterval(slow);
    };
  }, [refreshFast, refreshSlow]);
}
