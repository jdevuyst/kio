from app import AppHost, create_app


def check(host: AppHost) -> None:
    create_app(host).api.return___(1)
