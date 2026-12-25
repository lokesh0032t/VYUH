import { useMemo, useState } from "react";
import { ArrowDown, ArrowDownUp, ArrowUp, Cable } from "lucide-react";
import { cn } from "@/lib/utils";
import type { Tunnel } from "@/types";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { Badge } from "@/components/ui/badge";
import { TunnelStateBadge } from "@/components/common/badges";
import { EmptyState } from "@/components/common/EmptyState";
import { humanBytes, humanDuration } from "@/lib/format";

type SortKey = "id" | "agent" | "kind" | "state" | "traffic" | "duration";

export function TunnelsTable({
  tunnels,
  search = "",
  onSelect,
  selectedId,
  showEndpoints = false,
}: {
  tunnels: Tunnel[];
  search?: string;
  onSelect?: (id: string) => void;
  selectedId?: string | null;
  showEndpoints?: boolean;
}) {
  const [sort, setSort] = useState<{ key: SortKey; dir: 1 | -1 }>({ key: "id", dir: 1 });

  const rows = useMemo(() => {
    const q = search.trim().toLowerCase();
    const filtered = tunnels.filter((t) => !q || t.id.toLowerCase().includes(q) || t.agent_name.toLowerCase().includes(q) || t.kind.includes(q));
    return [...filtered].sort((a, b) => {
      let v = 0;
      switch (sort.key) {
        case "id": v = a.id.localeCompare(b.id); break;
        case "agent": v = a.agent_name.localeCompare(b.agent_name); break;
        case "kind": v = a.kind.localeCompare(b.kind); break;
        case "state": v = a.state.localeCompare(b.state); break;
        case "traffic": v = a.bytes_tx + a.bytes_rx - (b.bytes_tx + b.bytes_rx); break;
        case "duration": v = a.duration_secs - b.duration_secs; break;
      }
      return v * sort.dir;
    });
  }, [tunnels, search, sort]);

  const toggle = (key: SortKey) => setSort((s) => (s.key === key ? { key, dir: (s.dir * -1) as 1 | -1 } : { key, dir: 1 }));
  const Th = ({ k, children, className }: { k: SortKey; children: React.ReactNode; className?: string }) => (
    <TableHead className={className}>
      <button onClick={() => toggle(k)} className="inline-flex items-center gap-1 hover:text-foreground">
        {children}
        <ArrowDownUp className={cn("h-3 w-3", sort.key === k ? "text-foreground" : "text-muted-foreground/40")} />
      </button>
    </TableHead>
  );

  if (rows.length === 0) return <EmptyState icon={Cable} title="No tunnels match" hint="Create a tunnel or adjust your search." />;

  return (
    <Table>
      <TableHeader>
        <TableRow className="hover:bg-transparent">
          <Th k="id">ID</Th>
          <Th k="agent">Agent</Th>
          <Th k="kind">Type</Th>
          {showEndpoints && <TableHead>Local</TableHead>}
          {showEndpoints && <TableHead>Remote</TableHead>}
          <Th k="state">Status</Th>
          <Th k="traffic" className="text-right">Traffic</Th>
          <Th k="duration" className="text-right">Duration</Th>
        </TableRow>
      </TableHeader>
      <TableBody>
        {rows.map((t) => (
          <TableRow
            key={t.id}
            data-state={selectedId === t.id ? "selected" : undefined}
            onClick={() => onSelect?.(t.id)}
            className={onSelect ? "cursor-pointer" : ""}
          >
            <TableCell className="font-mono text-xs tnum">{t.id}</TableCell>
            <TableCell className="text-xs">{t.agent_name}</TableCell>
            <TableCell>
              <Badge variant="outline" className="uppercase">{t.kind}</Badge>
            </TableCell>
            {showEndpoints && <TableCell className="font-mono text-2xs text-muted-foreground tnum">{t.local_endpoint ?? "—"}</TableCell>}
            {showEndpoints && <TableCell className="font-mono text-2xs text-muted-foreground tnum">{t.remote_endpoint ?? "—"}</TableCell>}
            <TableCell><TunnelStateBadge state={t.state} /></TableCell>
            <TableCell className="text-right">
              <span className="inline-flex items-center gap-2 font-mono text-xs tnum text-muted-foreground">
                <span className="flex items-center gap-0.5 text-tx"><ArrowUp className="h-3 w-3" />{humanBytes(t.bytes_tx)}</span>
                <span className="flex items-center gap-0.5 text-rx"><ArrowDown className="h-3 w-3" />{humanBytes(t.bytes_rx)}</span>
              </span>
            </TableCell>
            <TableCell className="text-right font-mono text-xs tnum text-muted-foreground">{humanDuration(t.duration_secs)}</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}
