package dev.turzx.usage;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertThrows;

import org.junit.Test;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.MalformedURLException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.GeneralSecurityException;
import java.util.Base64;

public class DesktopDataTest {
    private static final String TOKEN = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    private static String selfSignedCertBase64Url() throws IOException, InterruptedException {
        Path key = Files.createTempFile("turzx-test-key", ".pem");
        try {
            Process p = new ProcessBuilder(
                    "openssl", "req", "-new", "-x509",
                    "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                    "-nodes", "-days", "2",
                    "-subj", "/CN=Turzx Test",
                    "-addext", "subjectAltName=IP:100.64.0.1",
                    "-keyout", key.toString(),
                    "-outform", "DER"
            ).redirectErrorStream(false).start();
            ByteArrayOutputStream der = new ByteArrayOutputStream();
            try (InputStream in = p.getInputStream()) {
                in.transferTo(der);
            }
            if (p.waitFor() != 0) {
                throw new IOException("openssl failed with exit code " + p.exitValue());
            }
            return Base64.getUrlEncoder().encodeToString(der.toByteArray());
        } finally {
            Files.deleteIfExists(key);
        }
    }

    @Test
    public void parseAcceptsTokenAndEmbeddedDerCertificate()
            throws GeneralSecurityException, IOException, InterruptedException {
        String cert = selfSignedCertBase64Url();
        DesktopData.Connection conn = DesktopData.parse(
                "https://100.64.0.1:8640#" + TOKEN + "." + cert, "/v1/snapshot");
        assertEquals("https://100.64.0.1:8640/v1/snapshot", conn.endpoint().toString());
        assertEquals(TOKEN, conn.token());
        assertNotNull(conn.socketFactory());

        DesktopData.Connection bare = DesktopData.parse(
                "https://100.64.0.1:8640#" + TOKEN, "/v1/wait?hold=15");
        assertEquals("https://100.64.0.1:8640/v1/wait?hold=15", bare.endpoint().toString());
        assertNull(bare.socketFactory());
    }

    @Test
    public void parseRejectsOversizeBadSchemeUserInfoQueryAndBadTokensOrCerts() {
        assertThrows(IllegalArgumentException.class,
                () -> DesktopData.parse("https://100.64.0.1:8640#" + "a".repeat(9000), "/v1/snapshot"));
        assertThrows(MalformedURLException.class,
                () -> DesktopData.parse("http://100.64.0.1:8640#" + TOKEN, "/v1/snapshot"));
        assertThrows(MalformedURLException.class,
                () -> DesktopData.parse("https://user@100.64.0.1:8640#" + TOKEN, "/v1/snapshot"));
        assertThrows(MalformedURLException.class,
                () -> DesktopData.parse("https://100.64.0.1:8640/?x=1#" + TOKEN, "/v1/snapshot"));
        assertThrows(MalformedURLException.class,
                () -> DesktopData.parse("https://100.64.0.1:8640/extra#" + TOKEN, "/v1/snapshot"));
        assertThrows(IllegalArgumentException.class,
                () -> DesktopData.parse("https://100.64.0.1:8640#short", "/v1/snapshot"));
        assertThrows(GeneralSecurityException.class,
                () -> DesktopData.parse("https://100.64.0.1:8640#" + TOKEN + ".AQID", "/v1/snapshot"));
    }
}
