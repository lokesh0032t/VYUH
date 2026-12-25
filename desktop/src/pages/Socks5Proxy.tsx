import { Globe } from "lucide-react";
import { api } from "@/services/api";
import { ProxyControlPanel } from "@/components/common/ProxyControlPanel";

export function Socks5Proxy() {
  return (
    <ProxyControlPanel
      title="SOCKS5 Proxy"
      subtitle="Local SOCKS5 TCP relay — bind a port and forward client traffic through the operator host."
      icon={Globe}
      defaultPort={1080}
      start={api.startSocks5}
      stop={api.stopSocks5}
      fetchStatus={api.getSocks5Status}
    />
  );
}
