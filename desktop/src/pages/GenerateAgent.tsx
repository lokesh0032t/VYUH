import { useState } from "react";
import { CheckCircle2, FileCog, Package, UserPlus } from "lucide-react";
import { api } from "@/services/api";
import { useToast } from "@/stores/toast";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { Field } from "@/components/common/Field";
import { KeyValue } from "@/components/common/KeyValue";
import { EmptyState } from "@/components/common/EmptyState";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { humanBytes } from "@/lib/format";

export function GenerateAgent() {
  const push = useToast((s) => s.push);
  const [caCert, setCaCert] = useState("./pki/ca.pem");
  const [caKey, setCaKey] = useState("./pki/ca.key");
  const [serverAddr, setServerAddr] = useState("0.0.0.0:8443");
  const [serverName, setServerName] = useState("vyuh-controller");
  const [outputPath, setOutputPath] = useState("./agent-config.toml");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ path: string; bytes: number } | null>(null);

  const generate = async () => {
    if (!caCert.trim() || !caKey.trim() || !serverAddr.trim() || !outputPath.trim()) {
      push({ tone: "warn", title: "Missing fields", description: "CA certificate, CA key, server address and output path are required." });
      return;
    }
    setBusy(true);
    try {
      const res = await api.generateAgentConfig({
        caCert: caCert.trim(),
        caKey: caKey.trim(),
        serverAddr: serverAddr.trim(),
        serverName: serverName.trim(),
        outputPath: outputPath.trim(),
      });
      setResult(res);
      push({ tone: "success", title: "Configuration generated", description: `Agent bundle written to ${res.path}.` });
    } catch (e) {
      push({ tone: "error", title: "Generation failed", description: String(e instanceof Error ? e.message : e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader title="Generate Agent" subtitle="Bundle a CA-signed agent configuration an operator can drop onto a new node." />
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
              <Field label="Output file path">
                <Input value={outputPath} onChange={(e) => setOutputPath(e.target.value)} className="font-mono" placeholder="./agent-config.toml" />
              </Field>
              <Button onClick={generate} disabled={busy} className="mt-1">
                <FileCog className="h-3.5 w-3.5" /> {busy ? "Generating…" : "Generate Configuration"}
              </Button>
            </div>
          </Panel>

          <Panel>
            <PanelHeader title="Result" icon={<Package />} />
            <div className="min-h-0 flex-1 p-4">
              {!result ? (
                <EmptyState icon={Package} title="No bundle yet" hint="Provide the CA material and server details, then generate a configuration." />
              ) : (
                <div className="flex flex-col gap-3">
                  <div className="flex items-center gap-2 rounded-md border border-online/40 bg-online/10 px-3 py-2 text-xs text-online">
                    <CheckCircle2 className="h-4 w-4 shrink-0" /> Configuration bundle ready.
                  </div>
                  <div>
                    <KeyValue label="Output path">{result.path}</KeyValue>
                    <KeyValue label="Size">{humanBytes(result.bytes)}</KeyValue>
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
