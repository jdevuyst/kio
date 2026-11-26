sig app v(5);
v(1) { breaking { add { mod api { host fn users(); } } } }
v(2) { breaking { add { mod api/users { host fn echo(); } } }; nonbreaking { add { mod api/users { pub fn run(); } } } }
v(3) { nonbreaking { remove { api.users; api/users.echo; } } }
v(4) { breaking { add { mod api/users { host fn echo(); } } } }
