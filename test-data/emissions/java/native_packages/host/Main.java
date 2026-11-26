public final class Main {
  private static void checkNames(Class<?> owner, String method) throws ReflectiveOperationException {
    var parameters = owner.getMethod(method, Object.class, Object.class).getParameters();
    if (!parameters[0].isNamePresent() || !parameters[0].getName().equals("packet")
        || !parameters[1].isNamePresent() || !parameters[1].getName().equals("p1")) {
      throw new AssertionError(method + " parameter metadata: " + java.util.Arrays.toString(parameters));
    }
  }

  public static void main(String[] args) throws ReflectiveOperationException {
    StringBuilder events = new StringBuilder();
    var alphaApi = alpha.Alpha.create(new alpha.AlphaHost() {
      public alpha.AlphaHost.Api api() {
        return new alpha.AlphaHost.Api() {
          public void first() { events.append("alpha:first;"); }
          public void second() { events.append("alpha:second;"); }
          public <T> T echo(T packet, T p1) { return packet; }
        };
      }
    }).api;
    checkNames(alpha.AlphaHost.Api.class, "echo");
    checkNames(alphaApi.getClass(), "echoed");
    if (!alphaApi.echoed("value", "second").equals("value")) {
      throw new AssertionError("generic JAR call");
    }
    alphaApi.ready();
    target.Target.create(new target.TargetHost() {
      public target.TargetHost.Api api() {
        return new target.TargetHost.Api() {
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
