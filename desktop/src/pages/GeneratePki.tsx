import { useState } from "react";
import { FileKey, FolderOutput, Shield } from "lucide-react";
import { api } from "@/services/api";
import { useToast } from "@/stores/toast";
import { PageHeader } from "@/components/common/PageHeader";
import { Panel, PanelHeader } from "@/components/common/Panel";
import { Field } from "@/components/common/Field";
import { EmptyState } from "@/components/common/EmptyState";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";

export function GeneratePki() {
  const push = useToast((s) => s.push);
  const [outputDir, setOutputDir] = useState("./pki");
  const [commonName, setCommonName] = useState("vyuh-controller");
  const [validityDays, setValidityDays] = useState(825);
  const [clientCount, setClientCount] = useState(4);
  const [busy, setBusy] = useState(false);
  const [files, setFiles] = useState<string[] | null>(null);

  const num = (v: string, fallback: number) => {
    const n = Number(v);
    return Number.isFinite(n) && n >= 0 ? Math.floor(n) : fallback;
  };

  const generate = async () => {
    if (!outputDir.trim() || !commonName.trim()) {
      push({ tone: "warn", title: "Missing fields", description: "Output directory and common name are required." });
      return;
    }
    setBusy(true);
    try {
      const res = await api.generatePki({ outputDir: outputDir.trim(), commonName: commonName.trim(), validityDays, clientCount });
      setFiles(res.files);
      push({ tone: "success", title: "Certificates generated", description: `${res.files.length} file(s) written to ${outputDir}.` });
    } catch (e) {
      push({ tone: "error", title: "Generation failed", description: String(e instanceof Error ? e.message : e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full flex-col">
      <div className="shrink-0 border-b border-border px-5 py-3.5">
        <PageHeader title="Generate PKI" subtitle="Create the CA, controller and client certificates used for the mTLS control plane." />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="mx-auto grid max-w-5xl grid-cols-1 gap-3 lg:grid-cols-2">
          <Panel>
            <PanelHeader title="Parameters" icon={<Shield />} />
            <div className="grid gap-3 p-4">
              <Field label="Output directory" hint="Directory where the certificate bundle is written.">
                <Input value={outputDir} onChange={(e) => setOutputDir(e.target.value)} className="font-mono" placeholder="./pki" />
              </Field>
              <Field label="Common name" hint="CN embedded in the CA and controller certificates.">
                <Input value={commonName} onChange={(e) => setCommonName(e.target.value)} className="font-mono" placeholder="vyuh-controller" />
              </Field>
              <div className="grid grid-cols-2 gap-3">
                <Field label="Validity (days)">
                  <Input type="number" value={validityDays} onChange={(e) => setValidityDays(num(e.target.value, 825))} className="font-mono" />
                </Field>
                <Field label="Client certificates" hint="Number of agent client certs.">
                  <Input type="number" value={clientCount} onChange={(e) => setClientCount(num(e.target.value, 0))} className="font-mono" />
                </Field>
              </div>
              <Button onClick={generate} disabled={busy} className="mt-1">
                <FileKey className="h-3.5 w-3.5" /> {busy ? "Generating…" : "Generate Certificates"}
              </Button>
            </div>
          </Panel>

          <Panel>
            <PanelHeader title="Generated files" icon={<FolderOutput />} />
            <div className="min-h-0 flex-1 p-4">
              {!files ? (
                <EmptyState icon={FolderOutput} title="No certificates yet" hint="Fill in the parameters and generate a certificate bundle." />
              ) : (
                <ul className="flex flex-col gap-1">
                  {files.map((f) => (
                    <li key={f} className="flex items-center gap-2 rounded-md border border-border bg-muted/20 px-2.5 py-1.5 font-mono text-xs text-foreground">
                      <FileKey className="h-3.5 w-3.5 shrink-0 text-muted-foreground" />
                      <span className="truncate">{f}</span>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </Panel>
        </div>
      </div>
    </div>
  );
}
