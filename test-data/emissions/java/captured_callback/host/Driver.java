import probe.Probe;

public class Driver {
  static Probe open(String name) {
    return Probe.create(() -> () -> System.out.print(name));
  }

  public static void main(String[] args) {
    var a = open("A").api;
    var saved = a.capture();
    var b = open("B").api;
    b.deliver(saved);
    a.deliver(b.capture());
    b.deliver(saved);
    System.out.println();
  }
}
