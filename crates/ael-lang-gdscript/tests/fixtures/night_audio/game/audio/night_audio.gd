extends "res://game/core/base.gd"
class_name NightAudio
signal heartbeat
const MAX_CHANNELS := 8
static var shared_count := 0
enum State { OFF, ON }
func test_audio_boot():
    pass
func _ready():
    var scene = load("./other.gd")
class Inner:
    const INNER_LIMIT := 2
    func run():
        pass
var library = preload("res://game/audio/library.gd")
