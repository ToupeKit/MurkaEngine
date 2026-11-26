global score = 0
print("level: lives", lives, "floor", Floor.y, "score text", Score.text)
func ready()
    print("level ready")
end
func update(dt)
    score += 1
    Score.text = f"Score: {score}"
end
func released("Floor")
    scene.switch("Menu")
end
