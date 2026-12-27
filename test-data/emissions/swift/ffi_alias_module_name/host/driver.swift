import Exp_api__run_arg0
struct Host: Exp_api__run_arg0Host {}
let pkg = Exp_api__run_arg0::create(host: Host())
let value: Exp_api__run_arg0::Package<Host>.Api.RunValue = Product(head: KioUnit(), tail: KioUnit())
_ = pkg.api.run(value)
print("alias module ok")
