package org.devlive.devforge.kotlin.debug;

import java.io.BufferedInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.util.LinkedHashMap;
import java.util.Map;

/** Reads the IDE's requests from standard input and answers them on standard output. */
public final class Main {
    private final PrintStream out;
    private long sequence;

    private Main(PrintStream out) {
        this.out = out;
    }

    public static void main(String[] args) throws IOException {
        PrintStream out = System.out;
        // Whatever a library prints would break the protocol.
        System.setOut(System.err);
        new Main(out).serve(new BufferedInputStream(System.in));
        System.exit(0);
    }

    private void serve(InputStream in) throws IOException {
        Session session = new Session(this::event);
        for (String text = read(in); text != null; text = read(in)) {
            Map<String, Object> request = Values.map(Json.parse(text));
            String command = String.valueOf(request.get("command"));
            Map<String, Object> answer = new LinkedHashMap<>();
            answer.put("type", "response");
            answer.put("request_seq", request.get("seq"));
            answer.put("command", command);
            try {
                answer.put("body", session.answer(command, Values.map(request.get("arguments"))));
                answer.put("success", true);
            } catch (Exception e) {
                answer.put("success", false);
                answer.put("message", Values.reason(e));
            }
            send(answer);
            if (command.equals("disconnect")) {
                return;
            }
            try {
                session.answered(command);
            } catch (RuntimeException e) {
                // The program ended meanwhile, which its own event tells.
                System.err.println(Values.reason(e));
            }
        }
        session.close();
    }

    private void event(String name, Map<String, Object> body) {
        Map<String, Object> event = new LinkedHashMap<>();
        event.put("type", "event");
        event.put("event", name);
        event.put("body", body);
        send(event);
    }

    private synchronized void send(Map<String, Object> message) {
        message.put("seq", ++sequence);
        byte[] bytes = Json.write(message).getBytes(StandardCharsets.UTF_8);
        byte[] head = ("Content-Length: " + bytes.length + "\r\n\r\n").getBytes(StandardCharsets.US_ASCII);
        out.write(head, 0, head.length);
        out.write(bytes, 0, bytes.length);
        out.flush();
    }

    /** The next message; null when there is none any more. */
    private static String read(InputStream in) throws IOException {
        int length = -1;
        while (true) {
            ByteArrayOutputStream line = new ByteArrayOutputStream();
            int b = in.read();
            while (b != '\n') {
                if (b < 0) {
                    return null;
                }
                line.write(b);
                b = in.read();
            }
            String text = new String(line.toByteArray(), StandardCharsets.US_ASCII).trim();
            if (text.isEmpty()) {
                if (length >= 0) {
                    byte[] body = in.readNBytes(length);
                    return body.length < length ? null : new String(body, StandardCharsets.UTF_8);
                }
            } else if (text.toLowerCase().startsWith("content-length:")) {
                length = Integer.parseInt(text.substring(15).trim());
            }
        }
    }
}
