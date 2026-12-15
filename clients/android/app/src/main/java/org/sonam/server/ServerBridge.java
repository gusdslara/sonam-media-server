package org.sonam.server;

/** Native Sonam server (Rust, same code as the desktop server). */
final class ServerBridge {
    static { System.loadLibrary("sonam_android"); }
    private ServerBridge() {}

    /**
     * Starts the server on 0.0.0.0:port. Returns null on success or an error message.
     * setupToken: key required to create the first account, also from 127.0.0.1
     * (other apps on the phone can reach loopback). Only this app knows it.
     */
    static native String start(String dataDir, int port, String setupToken);
    static native void stop();
    static native boolean isRunning();
}
