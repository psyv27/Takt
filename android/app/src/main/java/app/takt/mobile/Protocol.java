package app.takt.mobile;

import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.security.SecureRandom;
import java.util.Locale;

final class Protocol {
    static final String DEFAULT_ORIGIN = "https://92.5.16.202";
    private static final SecureRandom RANDOM = new SecureRandom();

    static String origin(String input) {
        URI u = URI.create(input.trim());
        String host = u.getHost();
        int port = u.getPort();
        if (!"https".equalsIgnoreCase(u.getScheme()) || host == null || u.getRawUserInfo() != null
                || u.getRawFragment() != null || u.getRawQuery() != null || !u.getRawPath().matches("/?")
                || !host.matches("[A-Za-z0-9.-]{1,253}") || host.endsWith(".")
                || port == 0 || port > 65535 || u.getRawAuthority().endsWith(":")) {
            throw new IllegalArgumentException();
        }
        host = host.toLowerCase(Locale.ROOT);
        if (host.matches("[0-9.]+")) {
            String[] octets = host.split("\\.");
            if (octets.length != 4) throw new IllegalArgumentException();
            for (String part : octets) {
                if (!part.matches("0|[1-9][0-9]{0,2}") || Integer.parseInt(part) > 255)
                    throw new IllegalArgumentException();
            }
        } else if (host.matches("(.+\\.)?(0x[a-f0-9]*|[0-9]+)")) {
            throw new IllegalArgumentException();
        }
        return "https://" + host + (port < 0 || port == 443 ? "" : ":" + port);
    }

    static String cookie(String header) {
        if (header == null) throw new IllegalArgumentException();
        String[] parts = header.split(";");
        if (!parts[0].matches("__Host-takt=[a-zA-Z0-9_-]{43}")) throw new IllegalArgumentException();
        int flags = 0;
        for (int i = 1; i < parts.length; i++) {
            String s = parts[i].trim().toLowerCase(Locale.ROOT);
            int bit;
            if (s.equals("secure")) bit = 1;
            else if (s.equals("httponly")) bit = 2;
            else if (s.equals("path=/")) bit = 4;
            else if (s.equals("samesite=strict")) bit = 8;
            else if (s.matches("max-age=[1-9][0-9]{0,8}")) bit = 16;
            else throw new IllegalArgumentException();
            if ((flags & bit) != 0) throw new IllegalArgumentException();
            flags |= bit;
        }
        if (flags != 31) throw new IllegalArgumentException();
        return parts[0];
    }

    static boolean validText(String s) {
        return !s.trim().isEmpty() && s.codePointCount(0, s.length()) <= 500
                && s.getBytes(StandardCharsets.UTF_8).length <= 2000
                && !s.matches("(?s).*[\\x00-\\x08\\x0b-\\x1f\\x7f-\\x9f\\u2028-\\u202e\\u2066-\\u2069].*");
    }

    static final class Draft {
        private String previous, nonce;
        boolean matches(String text) { return text.equals(previous); }
        String nonceFor(String text) {
            if (!text.equals(previous)) {
                byte[] bytes = new byte[16];
                RANDOM.nextBytes(bytes);
                StringBuilder result = new StringBuilder(32);
                for (byte b : bytes) result.append(String.format(Locale.ROOT, "%02x", b & 255));
                nonce = result.toString();
                previous = text;
            }
            return nonce;
        }
        void clear() { previous = nonce = null; }
    }
}
