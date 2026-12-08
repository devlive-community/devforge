package org.devlive.devforge.bridge;

import java.io.ByteArrayOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

/**
 * {@code Content-Length} framing, as the IDE's plugin processes use it: a header block ended by
 * an empty line, then that many bytes of UTF-8 JSON.
 */
public final class Framing {
    /** The largest body accepted or sent. */
    public static final int MAX_BYTES = 64 << 20;
    private static final int MAX_HEADER_LINE = 1024;

    private Framing() {
    }

    /** The next body, or {@code null} when the stream ends between frames. */
    public static String read(InputStream in) throws IOException {
        int length = -1;
        boolean first = true;
        while (true) {
            String line = readLine(in);
            if (line == null) {
                if (first) {
                    return null;
                }
                throw new EOFException("truncated frame header");
            }
            first = false;
            if (line.isEmpty()) {
                break;
            }
            int colon = line.indexOf(':');
            if (colon < 0) {
                throw new IOException("malformed header: " + line);
            }
            if (line.substring(0, colon).trim().equalsIgnoreCase("Content-Length")) {
                try {
                    length = Integer.parseInt(line.substring(colon + 1).trim());
                } catch (NumberFormatException bad) {
                    throw new IOException("bad Content-Length");
                }
            }
        }
        if (length < 0 || length > MAX_BYTES) {
            throw new IOException("missing or too large Content-Length");
        }
        byte[] body = in.readNBytes(length);
        if (body.length != length) {
            throw new EOFException("truncated frame body");
        }
        return new String(body, StandardCharsets.UTF_8);
    }

    private static String readLine(InputStream in) throws IOException {
        ByteArrayOutputStream line = new ByteArrayOutputStream();
        while (true) {
            int b = in.read();
            if (b < 0) {
                return line.size() == 0 ? null : fail("truncated header line");
            }
            if (b == '\n') {
                byte[] bytes = line.toByteArray();
                int end = bytes.length;
                if (end == 0 || bytes[end - 1] != '\r') {
                    throw new IOException("header line without CRLF");
                }
                return new String(bytes, 0, end - 1, StandardCharsets.US_ASCII);
            }
            line.write(b);
            if (line.size() > MAX_HEADER_LINE) {
                throw new IOException("header line too long");
            }
        }
    }

    private static String fail(String why) throws IOException {
        throw new EOFException(why);
    }

    /** Writes {@code body} as one frame and flushes. */
    public static void write(OutputStream out, String body) throws IOException {
        byte[] bytes = body.getBytes(StandardCharsets.UTF_8);
        if (bytes.length > MAX_BYTES) {
            throw new IOException("frame too large");
        }
        out.write(("Content-Length: " + bytes.length + "\r\n\r\n").getBytes(StandardCharsets.US_ASCII));
        out.write(bytes);
        out.flush();
    }
}
