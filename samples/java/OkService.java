package ok;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileReader;
import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.time.format.DateTimeFormatter;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.Random;
import java.util.Set;
import java.util.concurrent.locks.ReentrantLock;
import java.util.regex.Pattern;
import javax.crypto.Cipher;
import javax.servlet.http.HttpServletRequest;
import javax.servlet.http.HttpServletResponse;

/** BadService 와 비슷하지만 괜찮은 코드 */
public class OkService {
    private static final DateTimeFormatter DAY = DateTimeFormatter.ofPattern("yyyy");
    private static final String PASSWORD_KEY = "db.password";
    private static final Pattern DIGITS = Pattern.compile("[0-9]+");
    private static volatile OkService instance;
    private final ReentrantLock lock = new ReentrantLock();
    private final Object left = new Object();
    private final Object right = new Object();
    private final Map<String, String> names;
    private int count;

    OkService(Map<String, String> names) {
        this.names = names;
    }

    static OkService get() {
        if (instance == null) {
            synchronized (OkService.class) {
                if (instance == null) {
                    instance = new OkService(null);
                }
            }
        }
        return instance;
    }

    boolean isAdmin(String role) {
        return "admin".equals(role) || role == null;
    }

    boolean same(Integer a, Integer b) {
        return Objects.equals(a, b);
    }

    int length(String key) {
        String name = names.get(key);
        return name == null ? 0 : name.length();
    }

    int known(String key) {
        if (names.containsKey(key)) {
            return names.get(key).length();
        }
        return names.getOrDefault(key, "").length();
    }

    String find(List<String> all, String head) {
        for (String s : all) {
            if (s.startsWith(head)) {
                return s;
            }
        }
        return null;
    }

    int headLength(List<String> all) {
        String s = find(all, "a");
        if (s == null) {
            return 0;
        }
        return s.length();
    }

    String first(List<String> all) {
        return all.stream().filter(s -> s.isEmpty()).findFirst().orElse("");
    }

    String open(Optional<String> name) {
        return name.isPresent() ? name.get() : "";
    }

    int readOne(String path) throws IOException {
        try (FileInputStream in = new FileInputStream(path)) {
            return in.read();
        }
    }

    InputStream lend(String path) throws IOException {
        InputStream in = new FileInputStream(path);
        return in;
    }

    String line(String path) throws IOException {
        BufferedReader r = new BufferedReader(new FileReader(path));
        try {
            return r.readLine();
        } finally {
            r.close();
        }
    }

    void bump() {
        lock.lock();
        try {
            count++;
        } finally {
            lock.unlock();
        }
    }

    void swallow(String path) {
        try {
            readOne(path);
        } catch (IOException ignored) {
            // 없으면 처음 실행하는 것이다.
        }
    }

    String kind(int code) {
        String out = "";
        switch (code) {
            case 0:
            case 1:
                out = "작음";
                break;
            case 2:
                out = "보통";
                // fall through
            case 3:
                out = out + "!";
                break;
            default:
                throw new IllegalArgumentException("모름");
        }
        return out;
    }

    void prune(List<String> all) {
        all.removeIf(String::isEmpty);
        for (Iterator<String> it = all.iterator(); it.hasNext(); ) {
            if (it.next().isBlank()) {
                it.remove();
            }
        }
        for (String s : all) {
            if (s.equals("x")) {
                all.remove(s);
                break;
            }
        }
    }

    int sum(int[] xs) {
        int total = 0;
        for (int i = 0; i < xs.length; i++) {
            total += xs[i];
        }
        return total;
    }

    long area(int w, int h) {
        long size = (long) w * h;
        long day = 24 * 60 * 60;
        return size + day;
    }

    int bucket(Object key, int n) {
        return Math.floorMod(key.hashCode(), n);
    }

    String clean(String name, Path old) throws IOException {
        Files.delete(old);
        StringBuilder b = new StringBuilder(name);
        b.replace(0, 1, "a");
        return name.trim();
    }

    void start(Runnable job) {
        new Thread(job).start();
        job.run();
    }

    synchronized void take() throws InterruptedException {
        while (count == 0) {
            wait();
        }
        count--;
    }

    synchronized void give() {
        count++;
        notifyAll();
    }

    void both() {
        synchronized (left) {
            synchronized (right) {
                count++;
            }
        }
    }

    void bothAgain() {
        synchronized (left) {
            synchronized (right) {
                count--;
            }
        }
    }

    String etag(byte[] body) throws Exception {
        return new String(MessageDigest.getInstance("MD5").digest(body));
    }

    String makeToken() {
        byte[] b = new byte[16];
        new SecureRandom().nextBytes(b);
        return new String(b);
    }

    int dice() {
        return new Random().nextInt(6) + 1;
    }

    Cipher cipher() throws Exception {
        return Cipher.getInstance("AES/GCM/NoPadding");
    }

    void download(HttpServletRequest req, HttpServletResponse res) throws IOException {
        Path base = Paths.get("files").toRealPath();
        Path p = base.resolve(req.getParameter("name")).normalize();
        if (p.startsWith(base)) {
            res.getOutputStream().write(Files.readAllBytes(p));
        }
    }

    String join(List<String> all) {
        StringBuilder out = new StringBuilder();
        for (String s : all) {
            String part = s;
            part += ",";
            out.append(part);
        }
        return out.toString();
    }

    int digits(List<String> all) {
        int n = 0;
        for (String s : all) {
            if (DIGITS.matcher(s).matches()) {
                n++;
            }
        }
        return n;
    }

    long plain(int n) {
        long total = 0;
        for (int i = 0; i < n; i++) {
            total += i;
        }
        return total;
    }

    List<String> unique(List<String> all) {
        Set<String> seen = new HashSet<>();
        List<String> out = new ArrayList<>();
        for (String s : all) {
            if (seen.add(s)) {
                out.add(s);
            }
        }
        return out;
    }

    static class Point {
        int x;

        @Override
        public boolean equals(Object o) {
            return o == this || o instanceof Point && ((Point) o).x == x;
        }

        @Override
        public int hashCode() {
            return x;
        }
    }
}
