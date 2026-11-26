import names.Names;

public final class NoPackageHandle {
  Object wrong(Names<String> pkg) { return pkg.api.PickFirst; }
}
