import app.AppHost;
import app.Shapes;
abstract class ObsoleteBoxTo implements AppHost.Api<Integer, String> {
  @Override public <T> Object boxToKio(Shapes.Apply1<Shapes.Api.Box, T> value) { return Shapes.Api.Box.Storage.toNative(value); }
}
