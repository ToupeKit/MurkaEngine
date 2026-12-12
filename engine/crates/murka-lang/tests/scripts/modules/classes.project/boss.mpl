import "enemy"

class Boss extends enemy.Enemy
    func hit(amount)
        print("Boss.hit", amount)
        super.hit(amount // 2)
    end
end
