import proof.Proof;
import proof.Shapes;
import proof.Shapes.Api.Pack;
import proof.Shapes.Api.Wrap;

public final class Driver {
  public static void main(String[] args) {
    Object token = new Object();
    var wrapped = Wrap.of(token);
    var packed = new Pack(token);
    var opening = packed.value().<Integer>advance();

    int[] advances = {0};
    int[] calls = {0};
    var continuation = new Shapes.Callbacks.PackOpeningInput<Integer>() {
      public <T> Shapes.Fn1<T, Integer> advance() {
        advances[0]++;
        return value -> {
          if (value != token) throw new AssertionError("hidden value");
          return ++calls[0];
        };
      }
    };
    if (advances[0] != 0 || opening.apply(continuation) != 1) {
      throw new AssertionError("local opening");
    }
    var api = Proof.create().api;
    if (Wrap.value(api.keep(wrapped)) != token) throw new AssertionError("generic roundtrip");
    if (api.keepPack(packed).value().<Integer>advance().apply(continuation) != 2) {
      throw new AssertionError("existential roundtrip");
    }
    if (advances[0] != 2 || calls[0] != 2) throw new AssertionError("continuation stages");
    System.out.println("host-free generic and existential operations ok");
  }
}
