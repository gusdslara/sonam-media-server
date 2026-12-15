package org.sonam.tv;

import android.content.Context;
import android.net.nsd.NsdManager;
import android.net.nsd.NsdServiceInfo;
import android.os.Handler;
import android.os.Looper;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * Finds Sonam servers on the local network through DNS-SD (the server
 * announces "_http._tcp" with TXT app=sonam), so the TV does not need an IP
 * typed with the remote. Works where ".local" names do not resolve.
 */
final class Discovery {
    interface Listener { void onServers(Map<String, String> nameToOrigin); }

    private static final String TYPE = "_http._tcp.";
    private final NsdManager nsd;
    private final Listener listener;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final Map<String, String> found = new LinkedHashMap<>();
    /** Before Android 14 only one resolve may run at a time. */
    private final ArrayDeque<NsdServiceInfo> pending = new ArrayDeque<>();
    private boolean resolving;
    private NsdManager.DiscoveryListener discovery;

    Discovery(Context c, Listener listener) {
        this.nsd = (NsdManager) c.getSystemService(Context.NSD_SERVICE);
        this.listener = listener;
    }

    void start() {
        if (nsd == null || discovery != null) return;
        discovery = new NsdManager.DiscoveryListener() {
            @Override public void onStartDiscoveryFailed(String t, int code) { discovery = null; }
            @Override public void onStopDiscoveryFailed(String t, int code) {}
            @Override public void onDiscoveryStarted(String t) {}
            @Override public void onDiscoveryStopped(String t) {}
            @Override public void onServiceFound(NsdServiceInfo info) {
                synchronized (pending) { pending.add(info); }
                main.post(Discovery.this::next);
            }
            @Override public void onServiceLost(NsdServiceInfo info) {
                main.post(() -> { if (found.remove(info.getServiceName()) != null) listener.onServers(new LinkedHashMap<>(found)); });
            }
        };
        try { nsd.discoverServices(TYPE, NsdManager.PROTOCOL_DNS_SD, discovery); }
        catch (RuntimeException e) { discovery = null; }
    }

    void stop() {
        if (nsd != null && discovery != null) {
            try { nsd.stopServiceDiscovery(discovery); } catch (RuntimeException ignored) {}
        }
        discovery = null;
        synchronized (pending) { pending.clear(); }
    }

    private void next() {
        if (resolving || discovery == null) return;
        NsdServiceInfo info;
        synchronized (pending) { info = pending.poll(); }
        if (info == null) return;
        resolving = true;
        try {
            nsd.resolveService(info, new NsdManager.ResolveListener() {
                @Override public void onResolveFailed(NsdServiceInfo i, int code) { done(); }
                @Override public void onServiceResolved(NsdServiceInfo i) {
                    byte[] app = i.getAttributes().get("app");
                    InetAddress host = i.getHost();
                    if (app != null && "sonam".equals(new String(app, StandardCharsets.UTF_8))
                            && host instanceof Inet4Address) {
                        String origin = "http://" + host.getHostAddress() + ":" + i.getPort();
                        String name = i.getServiceName();
                        main.post(() -> { found.put(name, origin); listener.onServers(new LinkedHashMap<>(found)); });
                    }
                    done();
                }
            });
        } catch (RuntimeException e) { done(); }
    }

    private void done() { main.post(() -> { resolving = false; next(); }); }
}
