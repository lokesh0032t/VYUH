import { useEffect, useState } from "react";
import { CheckCircle2, FileCog, Hammer, Package, UserPlus } from "lucide-react";
import { api } from "@/services/api";
import { useToast } from "@/stores/toast";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { Field } from "@/components/common/Field";
import { KeyValue } from "@/components/common/KeyValue";
import { EmptyState } from "@/components/common/EmptyState";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { humanBytes } from "@/lib/format";

type Mode = "config" | "binary";
type Target = "linux" | "windows";

const SRC_ROOT_KEY = "vyuh-src-root";

type Result =
  | { kind: "config"; path: string; bytes: number }
  | { kind: "binary"; path: string; bytes: number; target: string; agentId: string };

export function GenerateAgent() {
  const push = useToast((s) => s.push);
  const [mode, setMode] = useState<Mode>("config");
  const [caCert, setCaCert] = useState("./pki/ca.pem");
  const [caKey, setCaKey] = useState("./pki/ca.key");
  const [serverAddr, setServerAddr] = useState("0.0.0.0:8443");
  const [serverName, setServerName] = useState("vyuh-controller");
  const [outputPath, setOutputPath] = useState("./agent-config.toml");
  const [target, setTarget] = useState<Target>("linux");
  const [srcRoot, setSrcRoot] = useState(() => localStorage.getItem(SRC_ROOT_KEY) ?? "");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<Result | null>(null);

  // Fill in the source folder found on this machine unless one was entered.
  useEffect(() => {
    if (localStorage.getItem(SRC_ROOT_KEY)) return;
    let active = true;
    api
      .findAgentSource()
      .then((found) => active && setSrcRoot((current) => current || found))
      .catch(() => {}); // Left empty; building explains what is missing.
    return () => {
      active = false;
    };
  }, []);

  const changeSrcRoot = (value: string) => {
    setSrcRoot(value);
    if (value.trim()) localStorage.setItem(SRC_ROOT_KEY, value.trim());
    else localStorage.removeItem(SRC_ROOT_KEY);
  };

  const setModeAndDefaults = (m: Mode) => {
    setMode(m);
    setResult(null);
    if (m === "config") setOutputPath("./agent-config.toml");
    else setOutputPath(target === "windows" ? "./vyuh-agent.exe" : "./vyuh-agent");
  };

  const setTargetAndPath = (t: Target) => {
    setTarget(t);
    if (mode === "binary") setOutputPath(t === "windows" ? "./vyuh-agent.exe" : "./vyuh-agent");
  };

  const run = async () => {
    if (!caCert.trim() || !caKey.trim() || !serverAddr.trim() || !outputPath.trim()) {
      push({ tone: "warn", title: "Missing fields", description: "CA certificate, CA key, server address and output path are required." });
      return;
    }
    setBusy(true);
    try {
      if (mode === "config") {
        const res = await api.generateAgentConfig({
          caCert: caCert.trim(),
          caKey: caKey.trim(),
          serverAddr: serverAddr.trim(),
          serverName: serverName.trim(),
          outputPath: outputPath.trim(),
        });
        setResult({ kind: "config", ...res });
        push({ tone: "success", title: "Configuration generated", description: `Agent bundle written to ${res.path}.` });
      } else {
        const res = await api.buildAgentBinary({
          caCert: caCert.trim(),
          caKey: caKey.trim(),
          serverAddr: serverAddr.trim(),
          serverName: serverName.trim(),
          target,
          outputPath: outputPath.trim(),
          srcRoot: srcRoot.trim(),
        });
        setResult({ kind: "binary", ...res });
        push({ tone: "success", title: "Agent binary built", description: `Standalone ${res.target} agent written to ${res.path}.` });
      }
    } catch (e) {
      push({ tone: "error", title: mode === "config" ? "Generation failed" : "Build failed", description: String(e instanceof Error ? e.message : e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader
          title="Generate Agent"
          subtitle="Issue a CA-signed agent identity — as a drop-in config bundle, or compiled into a single standalone executable."
          actions={
            <Tabs value={mode} onValueChange={(v) => setModeAndDefaults(v as Mode)}>
              <TabsList>
                <TabsTrigger value="config">Config bundle</TabsTrigger>
                <TabsTrigger value="binary">Standalone binary</TabsTrigger>
              </TabsList>
            </Tabs>
          }
        />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="mx-auto grid max-w-5xl grid-cols-1 gap-3 lg:grid-cols-2">
          <Panel>
            <PanelHeader title="Source material" icon={<UserPlus />} />
            <div className="grid gap-3 p-4">
              <Field label="CA certificate path" hint="The CA the agent pins the controller to.">
                <Input value={caCert} onChange={(e) => setCaCert(e.target.value)} className="font-mono" placeholder="./pki/ca.pem" />
              </Field>
              <Field label="CA key path" hint="Used to sign the embedded client certificate.">
                <Input value={caKey} onChange={(e) => setCaKey(e.target.value)} className="font-mono" placeholder="./pki/ca.key" />
              </Field>
              <Field label="Server address" hint="Address:port the agent dials back to.">
                <Input value={serverAddr} onChange={(e) => setServerAddr(e.target.value)} className="font-mono" placeholder="0.0.0.0:8443" />
              </Field>
              <Field label="Server name" hint="Expected TLS SNI / server name.">
                <Input value={serverName} onChange={(e) => setServerName(e.target.value)} className="font-mono" placeholder="vyuh-controller" />
              </Field>
              {mode === "binary" && (
                <Field label="Target platform" hint="Which OS the compiled agent runs on.">
                  <Select value={target} onValueChange={(v) => setTargetAndPath(v as Target)}>
                    <SelectTrigger><SelectValue /></SelectTrigger>
                    <SelectContent>
                      <SelectItem value="linux">Linux (x86-64)</SelectItem>
                      <SelectItem value="windows">Windows (x86-64, .exe)</SelectItem>
                    </SelectContent>
                  </Select>
                </Field>
              )}
              {mode === "binary" && (
                <Field label="Vyuh source folder" hint="Your clone of the Vyuh repo: the folder that contains Cargo.toml and crates/. Leave empty to search for it.">
                  <Input value={srcRoot} onChange={(e) => changeSrcRoot(e.target.value)} className="font-mono" placeholder="~/VYUH" />
                </Field>
              )}
              <Field label="Output file path">
                <Input value={outputPath} onChange={(e) => setOutputPath(e.target.value)} className="font-mono" />
              </Field>
              {mode === "binary" && (
                <div className="rounded-md border border-border bg-muted/20 px-2.5 py-2 text-2xs text-muted-foreground">
                  Compiles a single executable with the CA, a fresh agent certificate and the controller
                  address baked in — no config file to transfer. Requires a Rust toolchain and the Vyuh
                  source tree on this machine (Windows builds also need a mingw-w64 linker). The first
                  build can take a minute or two.
                </div>
              )}
              <Button onClick={run} disabled={busy} className="mt-1">
                {mode === "config" ? <FileCog className="h-3.5 w-3.5" /> : <Hammer className="h-3.5 w-3.5" />}
                {busy
                  ? mode === "config" ? "Generating…" : "Building…"
                  : mode === "config" ? "Generate Configuration" : "Build Standalone Agent"}
              </Button>
            </div>
          </Panel>

          <Panel>
            <PanelHeader title="Result" icon={<Package />} />
            <div className="min-h-0 flex-1 p-4">
              {!result ? (
                <EmptyState icon={Package} title="Nothing yet" hint={mode === "config" ? "Provide the CA material and server details, then generate a configuration." : "Provide the CA material, pick a target, then build a standalone agent."} />
              ) : (
                <div className="flex flex-col gap-3">
                  <div className="flex items-center gap-2 rounded-md border border-online/40 bg-online/10 px-3 py-2 text-xs text-online">
                    <CheckCircle2 className="h-4 w-4 shrink-0" /> {result.kind === "config" ? "Configuration bundle ready." : "Standalone agent built."}
                  </div>
                  <div>
                    <KeyValue label="Output path">{result.path}</KeyValue>
                    <KeyValue label="Size">{humanBytes(result.bytes)}</KeyValue>
                    {result.kind === "binary" && <KeyValue label="Target">{result.target}</KeyValue>}
                    {result.kind === "binary" && <KeyValue label="Agent ID">{result.agentId}</KeyValue>}
                    <KeyValue label="Server">{serverName || "—"}</KeyValue>
                    <KeyValue label="Dial-back">{serverAddr}</KeyValue>
                  </div>
                </div>
              )}
            </div>
          </Panel>
        </div>
      </div>
    </div>
  );
}
