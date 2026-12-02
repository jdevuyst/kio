import { create, type AppHost } from "../workdir/out/ts/app.js";
const host: AppHost = { api: { users_: { echo: () => null } } };
create(host).api.users.run();
const older: AppHost = { api: { users: () => null, users_: { echo: () => null } } };
create(older).api.users.run();
