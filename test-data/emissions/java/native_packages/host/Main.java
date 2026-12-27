import com.CVS.Alpha;
import com.CVS.AlphaHost;

public final class Main {
  private static void checkNames(Class<?> owner, String method) throws ReflectiveOperationException {
    var parameters = owner.getMethod(method, Object.class, Object.class).getParameters();
    if (!parameters[0].isNamePresent() || !parameters[0].getName().equals("packet")
        || !parameters[1].isNamePresent() || !parameters[1].getName().equals("record")) {
      throw new AssertionError(method + " parameter metadata: " + java.util.Arrays.toString(parameters));
    }
  }

  public static void main(String[] args) throws ReflectiveOperationException {
    StringBuilder events = new StringBuilder();
    var alphaApi = Alpha.create(new AlphaHost() {
      public AlphaHost.Api api() {
        return new AlphaHost.Api() {
          public void first() { events.append("alpha:first;"); }
          public void second() { events.append("alpha:second;"); }
          public <T> T echo(T packet, T record) { return packet; }
        };
      }
    }).api;
    checkNames(AlphaHost.Api.class, "echo");
    checkNames(alphaApi.getClass(), "echoed");
    var parameters = alphaApi.getClass().getMethod(
        "choose", Object.class, Object.class, Object.class, Object.class, Object.class).getParameters();
    var names = java.util.Arrays.stream(parameters).map(java.lang.reflect.Parameter::getName).toList();
    if (!names.equals(java.util.List.of("protected__", "protected_", "p2_", "p2", "java_"))
        || !alphaApi.choose(11, 22, 33, 44, 55).equals(11)) {
      throw new AssertionError("keyword and anonymous argument names: " + names);
    }
    if (!alphaApi.echoed("value", "second").equals("value")) {
      throw new AssertionError("generic JAR call");
    }
    alphaApi.ready();
    target.Beta.create(new target.BetaHost() {
      public target.BetaHost.Api api() {
        return new target.BetaHost.Api() {
          public void first() { events.append("beta:first;"); }
          public void second() { events.append("beta:second;"); }
        };
      }
    }).api.ready();
    if (!events.toString().equals("alpha:first;beta:second;")) {
      throw new AssertionError(events);
    }
    System.out.println("both native JARs called");
  }
}
