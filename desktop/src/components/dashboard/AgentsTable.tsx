import { useMemo, useState } from "react";
import { ArrowDownUp, Users } from "lucide-react";
import { cn } from "@/lib/utils";
import type { Agent } from "@/types";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { StatusLabel } from "@/components/common/StatusDot";
import { OsIcon } from "@/components/common/badges";
import { EmptyState } from "@/components/common/EmptyState";
import { relativeAgo } from "@/lib/format";

type SortKey = "id" | "hostname" | "os" | "status" | "tunnels" | "last_seen";

export function AgentsTable({
  agents,
  selectedId,
  onSelect,
  search = "",
}: {
  agents: Agent[];
  selectedId?: string | null;
  onSelect?: (id: string) => void;
  search?: string;
}) {
  const [sort, setSort] = useState<{ key: SortKey; dir: 1 | -1 }>({ key: "status", dir: 1 });

  const rows = useMemo(() => {
    const q = search.trim().toLowerCase();
    const filtered = agents.filter(
      (a) => !q || a.hostname.toLowerCase().includes(q) || a.name.toLowerCase().includes(q) || a.os.toLowerCase().includes(q) || (a.primary_ip ?? "").includes(q)
    );
    const rank = (a: Agent) => (a.status === "online" ? 0 : a.status === "stale" ? 1 : 2);
    return [...filtered].sort((a, b) => {
      let v = 0;
      switch (sort.key) {
        case "id": v = a.id.localeCompare(b.id); break;
        case "hostname": v = a.hostname.localeCompare(b.hostname); break;
        case "os": v = a.os.localeCompare(b.os); break;
        case "status": v = rank(a) - rank(b); break;
        case "tunnels": v = a.active_tunnels - b.active_tunnels; break;
        case "last_seen": v = a.last_seen_secs - b.last_seen_secs; break;
      }
      return v * sort.dir;
    });
  }, [agents, search, sort]);

  const toggle = (key: SortKey) => setSort((s) => (s.key === key ? { key, dir: (s.dir * -1) as 1 | -1 } : { key, dir: 1 }));
  const Th = ({ k, children, className }: { k: SortKey; children: React.ReactNode; className?: string }) => (
    <TableHead className={className}>
      <button onClick={() => toggle(k)} className="inline-flex items-center gap-1 hover:text-foreground">
        {children}
        <ArrowDownUp className={cn("h-3 w-3", sort.key === k ? "text-foreground" : "text-muted-foreground/40")} />
      </button>
    </TableHead>
  );

  if (rows.length === 0) return <EmptyState icon={Users} title="No agents match" hint="Adjust your search or wait for agents to connect." />;

  return (
    <Table>
      <TableHeader>
        <TableRow className="hover:bg-transparent">
          <Th k="id">ID</Th>
          <Th k="hostname">Hostname</Th>
          <Th k="os">OS</Th>
          <Th k="status">Status</Th>
          <Th k="tunnels" className="text-right">Tunnels</Th>
          <Th k="last_seen" className="text-right">Last seen</Th>
        </TableRow>
      </TableHeader>
      <TableBody>
        {rows.map((a) => (
          <TableRow
            key={a.id}
            data-state={selectedId === a.id ? "selected" : undefined}
            onClick={() => onSelect?.(a.id)}
            className="cursor-pointer"
          >
            <TableCell className="font-mono text-xs text-muted-foreground tnum">{a.name}</TableCell>
            <TableCell className="font-medium">{a.hostname}</TableCell>
            <TableCell>
              <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
                <OsIcon os={a.os} /> {a.os_label.split(" ")[0]}
              </span>
            </TableCell>
            <TableCell><StatusLabel status={a.status} /></TableCell>
            <TableCell className="text-right font-mono tnum">{a.active_tunnels}</TableCell>
            <TableCell className="text-right text-xs text-muted-foreground tnum">{relativeAgo(a.last_seen_secs)}</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}
