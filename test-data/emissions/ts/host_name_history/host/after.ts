import { create, type AppHost } from "../workdir/out/ts/app.js";
const host: AppHost = { api: { users: { echo: () => null } } };
create(host).api.users.run();
const older: AppHost = { api: { users_: () => null, users: { echo: () => null } } };
create(older).api.users.run();
