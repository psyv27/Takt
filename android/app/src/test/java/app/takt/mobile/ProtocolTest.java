package app.takt.mobile;

import org.junit.Test;
import static org.junit.Assert.*;

public class ProtocolTest {
    @Test public void acceptsCanonicalOriginsOnly() {
        assertEquals("https://127.0.0.1:8443",Protocol.origin("https://127.0.0.1:8443/"));
        assertEquals(Protocol.DEFAULT_ORIGIN,Protocol.origin(Protocol.DEFAULT_ORIGIN));
        assertEquals(Protocol.DEFAULT_ORIGIN,Protocol.origin("https://92.5.16.202:443/"));
        assertEquals("https://takt.example",Protocol.origin("https://TAKT.example:443"));
        for (String value : new String[]{"http://localhost","https://a@b","https://host/path",
                "https://host?x","https://host#x","https://host:65536","https://host:0",
                "https://127.1","https://0177.0.0.1","https://0x7f000001","https://host\r\nX-Test: 1"}) {
            assertThrows(IllegalArgumentException.class,()->Protocol.origin(value));
        }
    }
    @Test public void onlyAcceptsTheHostSession() {
        String cookie = "__Host-takt="+"a".repeat(43);
        String good = cookie+"; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age=43200";
        assertEquals(cookie,Protocol.cookie(good));
        for (String value : new String[]{good+"; Domain=example",good+"; Secure",good.replace("HttpOnly",""),
                good.replace("Strict","None"),good.replace("43200","0"),good.replace("Path=/","Path=/api")})
            assertThrows(IllegalArgumentException.class,()->Protocol.cookie(value));
    }
    @Test public void unchangedRetryKeepsNonceUntilAcknowledged() {
        Protocol.Draft d = new Protocol.Draft();
        String nonce = d.nonceFor("Привет");
        assertTrue(nonce.matches("[0-9a-f]{32}"));
        assertEquals(nonce,d.nonceFor("Привет"));
        assertNotEquals(nonce,d.nonceFor("Другое сообщение"));
        d.clear();
        assertFalse(d.matches("Другое сообщение"));
        assertNotEquals(nonce,d.nonceFor("Привет"));
    }
    @Test public void unicodeLimitsCountCodePoints() {
        assertTrue(Protocol.validText("😀".repeat(500)));
        assertFalse(Protocol.validText("😀".repeat(501)));
        assertTrue(Protocol.validText("Salam!\nПривет!"));
        assertFalse(Protocol.validText(" \n\t "));
        assertFalse(Protocol.validText("a\u0001b"));
    }
}
