from app import AppHost, create


def check(host: AppHost) -> None:
    create(host).api.return___(1)
