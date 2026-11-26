import proof.Proof;
import proof.Shapes;
import java.lang.reflect.Modifier;
import proof.Shapes.Api.Box;
import proof.Shapes.Api.Dictionary;
import proof.Shapes.Apply1;
import proof.Shapes.Callbacks.DictionaryPayload;
import proof.Shapes.Callbacks.DictionaryPayloadResult;
import proof.Shapes.Fn1;

public final class Driver {
  private static int selections;
  private static final class Store<T> {
    private T value;
    void set(T value) { this.value = value; }
    T get() { return value; }
  }

  public static void main(String[] args) {
    int bodyStages = 0;
    for (var nested : Shapes.class.getDeclaredClasses()) {
      if (nested.isInterface() && java.util.Arrays.stream(nested.getDeclaredMethods())
          .anyMatch(method -> method.getName().equals("advance"))) {
        bodyStages++;
        if (Modifier.isPublic(nested.getModifiers())) throw new AssertionError("body stage is public");
      }
    }
    if (bodyStages == 0) throw new AssertionError("expected a body-only callback");
    var api = Proof.create(new proof.ProofHost() {}).api;
    var result = new DictionaryPayloadResult() {
      public <B> Fn1<B, B> advance() { selections++; return value -> value; }
    };
    DictionaryPayload<DictionaryPayloadResult> callback = new DictionaryPayload<>() {
      public <A> Fn1<Fn1<A, A>, DictionaryPayloadResult> advance() {
        selections++;
        return fn -> { selections++; return result; };
      }
    };
    var dictionary = Dictionary.<Box>of(api.pass(callback));
    var store = new Store<DictionaryPayload<DictionaryPayloadResult>>();
    store.set(Dictionary.value(dictionary));
    Apply1<Box, DictionaryPayload<DictionaryPayloadResult>> opaque = Box.Storage.fromNative(store);
    if (api.forward(opaque) != opaque || Box.Storage.toNative(opaque) != store) {
      throw new AssertionError("opaque container identity");
    }
    var read = api.pass(store.get());
    if (read != callback || selections != 0) throw new AssertionError("callback identity");
    var fn = read.<String>advance();
    if (selections != 1) throw new AssertionError("outer selection");
    var next = fn.apply(s -> s);
    if (next != result || selections != 2) throw new AssertionError("function call");
    if (next.<Integer>advance().apply(19) != 19 || selections != 3) throw new AssertionError("result");
    System.out.println("canonical callback identity and stage effects verified");
  }
}
