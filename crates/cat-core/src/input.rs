use serde::{Deserialize, Serialize};

use crate::attention::WindowEvent;

/// 跨平台鼠标按键枚举
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// 由各平台壳层采集并统一转换的全局输入事件
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GlobalInput {
    /// 系统真实光标逻辑坐标（左上角为原点）
    PointerMove { x: f32, y: f32 },
    /// 鼠标按键按下
    MouseDown(MouseButton),
    /// 鼠标按键抬起
    MouseUp(MouseButton),
    /// 滚轮位移（逻辑像素，delta_x 向右为正，delta_y 向上为正）
    Scroll { delta_x: f32, delta_y: f32 },
    /// 预览一次加载动画，传 false 可以提前结束
    Loading(bool),
    /// 预览一次喵叫动作
    Meow,
    /// 全局键盘敲击（不含具体键值，只用于驱动打字动作）
    KeyStroke,
    /// 窗口列表变化（新弹出、最小化、关闭、置顶、全屏）。自由版用于事件响应。
    WindowEvent(WindowEvent),
}
