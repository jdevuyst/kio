import proof.Proof;
import proof.Shapes;
import proof.Shapes.Callbacks;

public final class Driver {
  public static void main(String[] args) {
    var api = Proof.create().api;
    api.ignored(new Callbacks.IgnoredInput<Shapes.Unit>() {
      public <T> Shapes.Fn1<T, Shapes.Unit> advance() { return value -> new Shapes.Unit(); }
    });
    api.selected(new Shapes.Unit(), new Callbacks.SelectedInput2() {
      public <T> Shapes.Fn1<T, T> advance() { return value -> value; }
    });
    api.named(new Callbacks.NamedMapper() {
      public <T> Shapes.Fn1<Shapes.Product<T, T>, T> advance() { return Shapes.Product::left; }
    });
    var callback = new Callbacks.Callback() {
      public <T> Shapes.Fn1<T, Shapes.Product<T, T>> advance() {
        return value -> new Shapes.Product<>(value, value);
      }
    };
    api.first(callback);
    api.second(callback);
    System.out.println("callback parameter labels verified");
  }
}
