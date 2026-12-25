package app.takt.mobile;

interface VisualCapture {
    interface Sink {
        // Caller never blocks on transport. False means frame was dropped.
        boolean frame(byte[] jpeg);
        void ended(String reason);
    }
    void close();
}
