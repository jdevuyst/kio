import ContactProbe

func forge<H: ContactProbeHost>(_: H.Type, name: H.ApiProvider.Text) {
    _ = ContactProbe.Package<H>.Api.WithProtected(name: name, protected: name)
}

func disclose<H: ContactProbeHost>(_: H.Type, name: H.ApiProvider.Text) {
    let row = ContactProbe.Package<H>.Api.WithSecret(name: name, secret: name)
    let _: H.ApiProvider.Text = row.secret
}

func aliasOnly<H: ContactProbeHost>(_ package: ContactProbe.Package<H>) {
    _ = package.records
}

func oldMemberPath<H: ContactProbeHost>(_ package: ContactProbe.Package<H>) {
    _ = package.api.name
}
