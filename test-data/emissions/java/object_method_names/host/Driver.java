import app.AppHost;
public final class Driver implements AppHost {
  @Override public AppHost.Clone clone_() { return () -> {}; }
  @Override public AppHost.Finalize finalize_() { return () -> {}; }
  @Override public AppHost.Api api() { return new AppHost.Api() {
    @Override public <T> void equals_(T value) {}
    @Override public <T> void getClass(T value) {}
  }; }
  public static void main(String[] args) { System.out.println("inherited method names remain legal"); }
}
