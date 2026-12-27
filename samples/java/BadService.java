package bad;

import java.io.*; // 기대: WildImport
import java.nio.file.Files;
import java.nio.file.Paths;
import java.security.MessageDigest;
import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Random;
import java.util.concurrent.locks.ReentrantLock;
import java.util.regex.Pattern;
import javax.crypto.Cipher;
import javax.servlet.http.HttpServletRequest;
import javax.servlet.http.HttpServletResponse;
import javax.xml.parsers.DocumentBuilderFactory;

/** 죽거나, 섞이거나, 뚫리는 자바 코드 */
public class BadService {
    private static final SimpleDateFormat DAY = new SimpleDateFormat("yyyy"); // 기대: ThreadShared
    private static final String DB_PASSWORD = "hunter2-prod-91"; // 기대: HardSecret
    private static BadService instance;
    private final ReentrantLock lock = new ReentrantLock();
    private final Object left = new Object();
    private final Object right = new Object();
    private final Map<String, String> names;
    private int count;

    BadService(Map<String, String> names) {
        this.names = names;
    }

    static BadService get() {
        if (instance == null) { // 기대: ThreadShared
            synchronized (BadService.class) {
                if (instance == null) {
                    instance = new BadService(null);
                }
            }
        }
        return instance;
    }

    boolean isAdmin(String role) {
        return role == "admin"; // 기대: OddCondition
    }

    boolean same(Integer a, Integer b) {
        return a == b; // 기대: OddCondition
    }

    int length(String key) {
        return names.get(key).length(); // 기대: NullDeref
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
        return s.length(); // 기대: NullDeref
    }

    String first(List<String> all) {
        return all.stream().filter(s -> s.isEmpty()).findFirst().get(); // 기대: NullDeref
    }

    String open(Optional<String> name) {
        return name.get(); // 기대: NullDeref
    }

    int readOne(String path) throws IOException {
        FileInputStream in = new FileInputStream(path); // 기대: LeakPath
        return in.read();
    }

    void bump() {
        lock.lock(); // 기대: LeakPath
        count += compute();
        lock.unlock();
    }

    int compute() {
        return count * 2;
    }

    void swallow(String path) {
        try {
            readOne(path);
        } catch (IOException e) { // 기대: Swallowed
        }
    }

    @SuppressWarnings("finally")
    int lost(String path) throws IOException {
        try {
            return readOne(path);
        } finally {
            return 0; // 기대: Swallowed
        }
    }

    String kind(int code) {
        String out = "";
        switch (code) {
            case 1:
                out = "작음"; // 기대: Fallthrough
            case 2:
                out = "보통";
                break;
            default:
                out = "모름";
        }
        return out;
    }

    void prune(List<String> all) {
        for (String s : all) {
            if (s.isEmpty()) {
                all.remove(s); // 기대: LoopMutation
            }
        }
    }

    int sum(int[] xs) {
        int total = 0;
        for (int i = 0; i <= xs.length; i++) {
            total += xs[i]; // 기대: Bounds
        }
        return total;
    }

    long area(int w, int h) {
        long size = w * h; // 기대: SizeMath
        return size;
    }

    int bucket(Object key, int n) {
        return Math.abs(key.hashCode()) % n; // 기대: SizeMath
    }

    void clean(String name, File old) {
        name.trim(); // 기대: IgnoredResult
        old.delete(); // 기대: IgnoredResult
    }

    void start(Runnable job) {
        new Thread(job).run(); // 기대: OddCondition
    }

    synchronized void take() throws InterruptedException {
        if (count == 0) {
            wait(); // 기대: ThreadShared
        }
        count--;
    }

    synchronized void give() throws InterruptedException {
        count++;
        notifyAll();
        Thread.sleep(100); // 기대: LockHeld
    }

    void leftFirst() {
        synchronized (left) {
            synchronized (right) { // 기대: LockOrder
                count++;
            }
        }
    }

    void rightFirst() {
        synchronized (right) {
            synchronized (left) { // 기대: LockOrder
                count--;
            }
        }
    }

    String hashPassword(String password) throws Exception {
        MessageDigest md = MessageDigest.getInstance("MD5"); // 기대: WeakSecurity
        return new String(md.digest(password.getBytes()));
    }

    String makeToken() {
        Random random = new Random();
        return Long.toHexString(random.nextLong()); // 기대: WeakSecurity
    }

    Cipher cipher() throws Exception {
        return Cipher.getInstance("AES/ECB/PKCS5Padding"); // 기대: WeakSecurity
    }

    Object parse(File xml) throws Exception {
        return DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(xml); // 기대: WeakSecurity
    }

    void download(HttpServletRequest req, HttpServletResponse res) throws IOException {
        String name = req.getParameter("name");
        res.getOutputStream().write(Files.readAllBytes(Paths.get("files", name))); // 기대: WebTaint
    }

    void hello(HttpServletRequest req, HttpServletResponse res) throws IOException {
        res.getWriter().println("<h1>" + req.getParameter("name") + "</h1>"); // 기대: WebTaint
    }

    String join(List<String> all) {
        String out = "";
        for (String s : all) {
            out += s; // 기대: Quadratic
        }
        return out;
    }

    int digits(List<String> all) {
        int n = 0;
        for (String s : all) {
            if (Pattern.compile("[0-9]+").matcher(s).matches()) { // 기대: LoopWaste
                n++;
            }
        }
        return n;
    }

    Long boxed(int n) {
        Long total = 0L;
        for (int i = 0; i < n; i++) {
            total += i; // 기대: LoopWaste
        }
        return total;
    }

    List<String> unique(List<String> all) {
        List<String> seen = new ArrayList<>();
        for (String s : all) {
            if (!seen.contains(s)) { // 기대: Quadratic
                seen.add(s);
            }
        }
        return seen;
    }

    void render(String text, boolean bold, boolean wrap, boolean dark) { // 기대: BoolParams
        System.out.println(text + bold + wrap + dark);
    }

    static class Point {
        int x;

        @Override
        public boolean equals(Object o) { // 기대: OddCondition
            return o instanceof Point && ((Point) o).x == x;
        }
    }
}
