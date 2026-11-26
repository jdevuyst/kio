import ProviderProbe

func wrongResults<H: ProviderProbeHost>(_ package: ProviderProbe.Package<H>) {
    let _: String = package.api.relay(42)
    let _: Int = package.api.relay("wrong")
    let _: (H.ApiProvider.Number) -> String = package.api.hostLater()
}
