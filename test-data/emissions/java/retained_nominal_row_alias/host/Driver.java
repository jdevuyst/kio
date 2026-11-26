import archive.ArchiveHost;
import archive.Shapes.Records.Former;
import archive.Shapes.Records.Former_;

@SuppressWarnings("deprecation")
public final class Driver implements ArchiveHost.Api<String> {
  @Override public Former<String> lookup(Former<String> value) { return value; }
  @Override public void ping() {}

  public static void main(String[] args) {
    var host = new Driver();
    var old = new Former<>("old");
    if (host.lookup(old) != old) throw new AssertionError("retained nominal");
    host.ping();
    var row = new Former_<>(Former_.of("Ada", "ada@example.test"));
    System.out.println(row.name() + " <" + row.email() + ">");
  }
}
