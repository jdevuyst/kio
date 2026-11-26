import app.App;
import app.AppHost;
import app.Shapes;
import app.Shapes.Api.Entry;
import app.Shapes.Callbacks.DictionaryPayload;
import app.Shapes.Callbacks.EntryField2;

public final class Driver {
  public static void main(String[] args) {
    int[] calls = {0, 0};
    var identity = new EntryField2() {
      public <T> Shapes.Fn1<T, T> advance() { return value -> { calls[0]++; return value; }; }
    };
    var discard = new DictionaryPayload<Shapes.Unit>() {
      public <T> Shapes.Fn1<T, Shapes.Unit> advance() {
        return value -> { calls[1]++; return new Shapes.Unit(); };
      }
    };
    var api = App.create(new AppHost() {}).api;
    api.select(Entry.of(identity).right());
    api.discard(discard);
    if (calls[0] != 1 || calls[1] != 1) throw new AssertionError("callback invocations");
    System.out.println("row and frozen payload callbacks ok");
  }
}
