# =====================================================================
# 1. 필수 라이브러리 임포트 및 GPU 실행 환경 설정
# =====================================================================
#%pip install tensorflow

import os
import random
import numpy as np
import matplotlib.pyplot as plt
import tensorflow as tf
import keras

layers = keras.layers
models = keras.models

# 시스템에 장착된 물리적 GPU 장치 목록 확인
gpus = tf.config.list_physical_devices('GPU')

if gpus:
    try:
        # TensorFlow가 GPU 메모리를 한 번에 전부 독점하지 않고,
        # 필요한 만큼만 동적으로 나누어 할당하도록 메모리 점진적 증가(Memory Growth) 설정
        for gpu in gpus:
            tf.config.experimental.set_memory_growth(gpu, True)
        print(f'[환경 설정] GPU 가속 활성화 완료: 총 {len(gpus)}개의 GPU 사용 가능')
    except RuntimeError as e:
        # 프로그램 시작 후 초기화 시점에만 설정 가능하므로 예외 처리
        print(f'[환경 설정] GPU 메모리 설정 중 오류 발생: {e}')
else:
    print('[환경 설정] 사용 가능한 GPU가 감지되지 않아 CPU 환경에서 실행됩니다.')
# =====================================================================
# 2. Matplotlib 그래프 시각화용 한글 폰트 설정
# =====================================================================
def set_korean_font():
    """
    그래프 출력 시 한글 깨짐(Tofu 현상)을 방지하기 위해 시스템에 설치된
    한국어 글꼴을 우선순위에 따라 설정하고, 마이너스 부호 깨짐을 방지합니다.
    """
    # OS별(Linux, Windows, macOS) 대표 한국어 폰트 목록
    korean_fonts = [
        'Noto Sans CJK KR',  # 리눅스 배포판 기본 CJK 폰트
        'NanumGothic',      # 나눔고딕
        'Malgun Gothic',    # 윈도우 맑은 고딕
        'AppleGothic',      # 맥OS 애플고딕
        'Noto Sans KR'      # 구글 노토산스 KR
    ]
    
    # Matplotlib의 폰트 패밀리 기본값으로 지정
    plt.rcParams['font.sans-serif'] = korean_fonts
    
    # 축 눈금의 음수 부호('-')가 유니코드 특수문자 문제로 깨지는 현상 방지
    plt.rcParams['axes.unicode_minus'] = False

# 한글 폰트 설정 함수 실행
set_korean_font()
print('[환경 설정] 한글 폰트 및 유니코드 마이너스 설정이 적용되었습니다.')
# =====================================================================
# 3. 데이터 전처리 및 시계열 데이터셋 구축 함수
# =====================================================================
def numbers_to_ohbin(numbers):
    """
    로또 당첨 번호 6개(1~45)를 45차원 멀티-핫(Multi-hot) 벡터로 변환합니다.
    
    Args:
        numbers (iterable): 당첨 번호 6개 (예: [2, 8, 19, 22, 32, 42])
    Returns:
        np.ndarray: 길이가 45이고 해당 번호 위치 인덱스에 1.0, 나머지는 0.0인 배열
    """
    # 45개 숫자를 나타낼 수 있는 0으로 채워진 1차원 배열 생성 (dtype=float32)
    ohbin = np.zeros(45, dtype=np.float32)
    
    for number in numbers:
        # 파이썬 인덱스는 0부터 시작하므로 번호에서 1을 뺍니다 (1번 -> 인덱스 0, 45번 -> 인덱스 44)
        idx = int(number) - 1
        if 0 <= idx < 45:
            ohbin[idx] = 1.0
            
    return ohbin


def ohbin_to_numbers(ohbin):
    """
    45차원 멀티-핫 벡터를 사람이 읽을 수 있는 로또 번호(1~45) 리스트로 역변환합니다.
    
    Args:
        ohbin (np.ndarray): 길이가 45인 멀티-핫 또는 확률 벡터
    Returns:
        list: 1.0(또는 임계값 0.5 이상)으로 활성화된 번호들의 오름차순 리스트
    """
    return [idx + 1 for idx, val in enumerate(ohbin) if val >= 0.5]


def prepare_dataset(file_path='./lotto.csv', val_ratio=0.15):
    """
    CSV 파일로부터 로또 당첨 이력을 로드하고, LSTM 학습을 위한 시계열 데이터셋을 생성합니다.
    
    [데이터 구조]
    - X (입력): t 회차의 당첨 번호 멀티-핫 벡터
    - y (타깃): t + 1 회차의 당첨 번호 멀티-핫 벡터 (다음 회차 예측)
    
    [데이터 분할 원칙]
    - 로또 데이터는 회차 순서(시간축)가 중요하므로 무작위 셔플(Random Shuffle)을 하지 않고,
    - 과거 데이터를 훈련(Train)용으로, 가장 최근 데이터를 검증(Validation)용으로 순차 분할합니다.
    """
    # CSV 파일 로드: 각 행은 [회차, 번호1, 번호2, 번호3, 번호4, 번호5, 번호6, 보너스, 당첨금...]
    rows = np.loadtxt(file_path, delimiter=',')
    print(f'[데이터 로드] 총 {len(rows)}개 회차의 데이터가 로드되었습니다. (컬럼 수: {rows.shape[1]})')

    # 컬럼 인덱스 1~6에 해당하는 6개의 메인 당첨 번호를 멀티-핫 벡터로 변환
    # x_samples: 0번째 회차부터 마지막 바로 전 회차까지 (0 ~ N-2)
    # y_samples: 1번째 회차부터 마지막 회차까지 (1 ~ N-1)
    x_samples = [numbers_to_ohbin(row[1:7]) for row in rows[:-1]]
    y_samples = [numbers_to_ohbin(row[1:7]) for row in rows[1:]]

    # Keras LSTM 입력 형식인 3차원 텐서로 변환: (배치 크기, 타임스텝 수=1, 특성 차원=45)
    X = np.expand_dims(np.array(x_samples, dtype=np.float32), axis=1)
    y = np.array(y_samples, dtype=np.float32)

    # 시계열 순서를 보존하여 Train 세트와 Validation 세트로 분할
    split_idx = int(len(X) * (1 - val_ratio))
    X_train, y_train = X[:split_idx], y[:split_idx]
    X_val, y_val = X[split_idx:], y[split_idx:]

    print(f'[데이터 분할] 훈련 데이터(Train): {X_train.shape[0]}개 | 검증 데이터(Val): {X_val.shape[0]}개')
    print(f'              입력 X 형상: {X.shape} | 출력 y 형상: {y.shape}')
    
    return X_train, y_train, X_val, y_val, rows
# =====================================================================
# 4. LSTM 기반 다중 레이블 분류 모델 아키텍처 정의
# =====================================================================
def create_model(input_shape=(1, 45)):
    """
    LSTM 순환 신경망 기반의 로또 번호 예측 모델을 생성하고 컴파일합니다.
    
    [모델 설계 설명]
    1. Input: (타임스텝=1, 특성=45) 크기의 입력 벡터 수신
    2. LSTM (128 유닛): 이전 회차의 번호 패턴과 조합 특성을 추출하는 순환 신경망 계층
    3. Dropout (0.2): 훈련 과정에서 뉴런의 20%를 무작위로 비활성화하여 과적합(Overfitting) 억제
    4. Dense (45 유닛, Sigmoid): 
       - 45개 공 각각이 다음 회차에 당첨될 독립적인 확률(0.0 ~ 1.0)을 개별 산출
       - 단일 클래스 분류가 아닌 6개 공을 동시에 뽑는 '다중 레이블 분류'이므로
         Softmax(합이 1) 대신 Sigmoid(독립 확률)를 사용해야 합니다.
    5. 손실 함수: binary_crossentropy
    6. 최적화 도구: Adam (적응형 모멘텀 학습률 0.001)
    """
    inputs = layers.Input(shape=input_shape, name='Input_Layer')
    
    # LSTM 계층: 마지막 타임스텝의 출력만 전달 (return_sequences=False)
    x = layers.LSTM(128, return_sequences=False, name='LSTM_Layer')(inputs)
    
    # 과적합 방지를 위한 드롭아웃 계층
    x = layers.Dropout(0.2, name='Dropout_Layer')(x)
    
    # 45개 번호 각각의 독립적인 확률을 출력하는 완전 연결 계층
    outputs = layers.Dense(45, activation='sigmoid', name='Output_Layer')(x)

    model = models.Model(inputs=inputs, outputs=outputs, name='Lotto_LSTM_Model')
    
    # 모델 컴파일: 다중 레이블 이진 교차 엔트로피 및 이진 정확도 지표 설정
    model.compile(
        loss='binary_crossentropy',
        optimizer=keras.optimizers.Adam(learning_rate=0.001),
        metrics=['binary_accuracy']
    )
    return model
# =====================================================================
# 5. 모델 예측 확률 기반 로또 번호 추첨 알고리즘
# =====================================================================
def sample_numbers_from_probability(nums_prob, count=6, method='weighted', temperature=1.0):
    """
    모델이 추론한 45개 번호의 출현 확률 분포를 기반으로 중복 없이 6개의 번호를 선택합니다.
    
    Args:
        nums_prob (np.ndarray): 45개 번호의 예측 확률 (0.0 ~ 1.0)
        count (int): 선택할 번호의 개수 (기본 6개)
        method (str):
            - 'weighted': 확률을 가중치로 삼아 비복원 무작위 추출 (추천 번호 생성용)
            - 'top_k': 확률이 가장 높은 상위 count개 번호를 직접 선택 (결정론적 방식)
        temperature (float): 
            - 확률 분포의 다양성을 조절하는 온도 매개변수
            - temperature < 1.0: 확률이 높은 상위 번호에 가중치가 더욱 집중됨 (보수적)
            - temperature = 1.0: 모델 예측 확률을 정규화하여 그대로 반영
            - temperature > 1.0: 번호 간 확률 격차를 완화하여 더 고른 무작위 추출 유도 (모험적)
    Returns:
        list: 오름차순으로 정렬된 당첨 번호 리스트 (1~45)
    """
    probs = np.array(nums_prob, dtype=np.float64)

    # 상위 TOP-K 번호를 직접 선택하는 방식
    if method == 'top_k':
        # 확률이 큰 순서대로 인덱스를 추출하여 +1 (1번부터 시작)
        selected = np.argsort(probs)[-count:] + 1
        return sorted(int(n) for n in selected)

    # 수치적 안정성을 위해 확률값 하한 클리핑 (로그 연산 시 0 에러 방지)
    probs = np.clip(probs, 1e-7, 1.0)
    
    # 온도(Temperature) 스케일링을 통한 확률 재조정
    log_probs = np.log(probs) / max(temperature, 1e-5)
    exp_probs = np.exp(log_probs - np.max(log_probs))  # 오버플로우 방지용 정규화
    norm_probs = exp_probs / np.sum(exp_probs)        # 확률의 총합이 1이 되도록 정규화

    # 비복원 무작위 추출 (replace=False -> 중복 공 없이 6개 추첨)
    selected = np.random.choice(np.arange(1, 46), size=count, replace=False, p=norm_probs)
    return sorted(int(n) for n in selected)
# =====================================================================
# 6. 모델 학습 과정 손실(Loss) 및 정확도(Accuracy) 시각화 함수
# =====================================================================
def plot_history(history):
    """
    에포크 진행에 따른 훈련 손실(Train Loss)과 검증 손실(Val Loss),
    그리고 이진 분류 정확도의 변화 추이를 나란히 시각화합니다.
    """
    train_loss = history.history.get('loss', [])
    val_loss = history.history.get('val_loss', [])
    train_acc = history.history.get('binary_accuracy', [])
    val_acc = history.history.get('val_binary_accuracy', [])

    epochs = range(1, len(train_loss) + 1)

    plt.figure(figsize=(14, 5))

    # [서브플롯 1] 에포크별 손실(Loss) 추이
    plt.subplot(1, 2, 1)
    plt.plot(epochs, train_loss, 'b-', label='훈련 손실 (Train Loss)')
    if val_loss:
        plt.plot(epochs, val_loss, 'r--', label='검증 손실 (Val Loss)')
    plt.title('에포크별 손실(Loss) 변화 추이', fontsize=12)
    plt.xlabel('에포크(Epoch)', fontsize=10)
    plt.ylabel('이진 교차 엔트로피 손실', fontsize=10)
    plt.legend()
    plt.grid(True, linestyle='--', alpha=0.6)

    # [서브플롯 2] 에포크별 이진 분류 정확도(Binary Accuracy) 추이
    if train_acc:
        plt.subplot(1, 2, 2)
        plt.plot(epochs, train_acc, 'b-', label='훈련 정확도 (Train Acc)')
        if val_acc:
            plt.plot(epochs, val_acc, 'r--', label='검증 정확도 (Val Acc)')
        plt.title('에포크별 이진 분류 정확도(Accuracy) 추이', fontsize=12)
        plt.xlabel('에포크(Epoch)', fontsize=10)
        plt.ylabel('정확도', fontsize=10)
        plt.legend()
        plt.grid(True, linestyle='--', alpha=0.6)

    plt.tight_layout()
    plt.show()
# =====================================================================
# 7. 전체 파이프라인 실행: 데이터 준비 -> 모델 생성 -> 훈련 및 검증
# =====================================================================

# [단계 1] 데이터셋 로드 및 Train/Val 시계열 분할
X_train, y_train, X_val, y_val, raw_rows = prepare_dataset('./lotto.csv', val_ratio=0.15)

# [단계 2] LSTM 모델 생성 및 아키텍처 요약 확인
model = create_model(input_shape=(1, 45))
model.summary()

# [단계 3] 과적합 방지를 위한 조기 종료(Early Stopping) 콜백 정의
# 검증 손실(val_loss)이 20 에포크 동안 개선되지 않으면 훈련을 조기 중단하고 가장 우수했던 가중치를 복원
callbacks = [
    keras.callbacks.EarlyStopping(
        monitor='val_loss',
        patience=20,
        restore_best_weights=True,
        verbose=1
    )
]

# [단계 4] 모델 훈련 실행 (표준 Keras fit 파이프라인)
# batch_size: 한 번에 처리할 샘플 수
# epochs: 전체 데이터셋을 반복 학습할 최대 횟수
history = model.fit(
    X_train,
    y_train,
    validation_data=(X_val, y_val),
    epochs=100,
    batch_size=16,
    callbacks=callbacks,
    verbose=1
)

# [단계 5] 학습 곡선 시각화 (손실 및 정확도)
plot_history(history)
# =====================================================================
# 8. 최신 회차 데이터를 통한 '다음 미도래 회차' 예측 및 추천 번호 생성
# =====================================================================

# CSV 파일의 가장 마지막 행(-1)은 현재까지 실제 추첨이 완료된 '가장 최신 회차' 데이터입니다.
latest_round = int(raw_rows[-1, 0])                     # 최신 회차 번호
latest_numbers = raw_rows[-1, 1:7].astype(int).tolist() # 최신 회차 당첨 번호 6개
next_round = latest_round + 1                          # 우리가 예측하고자 하는 다음 회차

print('=' * 60)
print(f'● 현재 데이터상 최신 회차 : {latest_round}회')
print(f'● 최신 회차 실제 당첨번호 : {latest_numbers}')
print(f'● 모델이 예측할 목표 회차 : {next_round}회')
print('=' * 60)

# [핵심] 최신 회차의 당첨 번호를 45차원 멀티-핫 벡터로 인코딩한 뒤, 3차원 입력 형상으로 변환
latest_input = numbers_to_ohbin(raw_rows[-1, 1:7]).reshape(1, 1, 45)

# 모델을 통해 다음 회차 45개 공 각각의 출현 확률 추론 (크기: 45)
next_pred_probs = model.predict(latest_input, verbose=0)[0]

# [결과 출력 1] 가중치 기반 비복원 무작위 추첨 5세트 생성
print(f'\n[ {next_round}회차 추천 번호 (가중치 확률 기반 비복원 추첨 5세트) ]')
for set_idx in range(1, 6):
    # 다양성을 위해 temperature=1.0으로 설정
    nums = sample_numbers_from_probability(next_pred_probs, count=6, method='weighted', temperature=1.0)
    print(f'  세트 {set_idx}: {nums}')

# [결과 출력 2] 모델이 예측한 확률이 가장 높은 번호 TOP 6
top6_nums = sample_numbers_from_probability(next_pred_probs, count=6, method='top_k')
print(f'\n[ {next_round}회차 모델 예측 확률 상위 TOP 6 번호 ]')
print(f'  TOP 6 : {top6_nums}')
print('=' * 60)
