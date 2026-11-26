import names.Shapes;
public final class WrongStorage {
  Object wrong(Shapes.Apply1<Shapes.Api.Box, String> value) {
    return Shapes.Api.Storage.KioStorage.toNative(value);
  }
}
