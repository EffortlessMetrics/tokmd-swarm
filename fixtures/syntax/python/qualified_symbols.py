class First:
    async def repeat(self):
        def repeat():
            return "λ"
        return repeat()


class Other:
    def repeat(self):
        def éclair(): return "🍵"
        return éclair()


decoy = "def ghost(): pass"
