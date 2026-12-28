def wrap(fn):
    return fn


@wrap
async def collect(value):
    def repeat(item):
        return item

    class Inner:
        def repeat(self):
            return "λ"

    return repeat(value)


class First:
    @wrap
    def repeat(self):
        return "one"

    def _hidden(self):
        return 1


class Second:
    def repeat(self):
        return "two"


class _Local:
    def repeat(self):
        return "local"
