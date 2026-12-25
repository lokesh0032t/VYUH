import { Network } from "lucide-react";
import { api } from "@/services/api";
import { ProxyControlPanel } from "@/components/common/ProxyControlPanel";

export function HttpProxy() {
  return (
    <ProxyControlPanel
      title="HTTP Proxy"
      subtitle="HTTP CONNECT relay — tunnel client connections over an HTTP proxy endpoint."
      icon={Network}
      defaultPort={8080}
      start={api.startHttpProxy}
      stop={api.stopHttpProxy}
      fetchStatus={api.getHttpProxyStatus}
    />
  );
}
