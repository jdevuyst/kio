import { create, type AppHost } from "../workdir/out/ts/app.js";

const newHost: AppHost = {
  api: {
    open: () => "live",
  },
};

const pkg = create(newHost);
const echoed: string = pkg.api.echo("new host supplies only live items");
void echoed;
