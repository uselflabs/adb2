### home drift stock_first(S0) -> stock_last(S3)
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| screenshot | 1343.0 | 1374.4 | 0.98× | +2.3 |
exit 0
### home warm drift stock -> stock_again
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| screenshot | 1364.7 | 1379.9 | 0.99× | +1.1 |
exit 0
### home stock(pooled S0-S3) vs cold
| screenshot | 1373.8 | 1376.2 | 1.00× | +0.2 |
### home stock(pooled S0-S3) vs coldA
| screenshot | 1373.8 | 1375.7 | 1.00× | +0.1 |
### home stock(pooled S0-S3) vs coldB
| screenshot | 1373.8 | 1376.7 | 1.00× | +0.2 |
### home stock(pooled S0-S3) vs b2b
| screenshot | 1373.8 | 1415.8 | 0.97× | +3.1 |
### home stock(pooled S0-S3) vs after
| screenshot | 1373.8 | 806.1 | 1.70× | -41.3 |
### home stock(pooled S0-S3) vs nobg1
| screenshot | 1373.8 | 1380.8 | 0.99× | +0.5 |
### home stock(pooled S0-S3) vs nobg2
| screenshot | 1373.8 | 1467.1 | 0.94× | +6.8 |
### home warm: stock vs adb2 / pipe
| screenshot | 1364.7 | 810.1 | 1.68× | -40.6 |
| screenshot | 1364.7 | 741.6 | 1.84× | -45.7 |
### settings drift stock_first(S0) -> stock_last(S3)
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| screenshot | 839.0 | 878.5 | 0.96× | +4.7 |
exit 0
### settings warm drift stock -> stock_again
| bench | base median ms | cand median ms | speedup (base/cand) | drift % |
|---|---:|---:|---:|---:|
| screenshot | 872.0 | 871.0 | 1.00× | -0.1 |
exit 0
### settings stock(pooled S0-S3) vs cold
| screenshot | 874.3 | 880.7 | 0.99× | +0.7 |
### settings stock(pooled S0-S3) vs coldA
| screenshot | 874.3 | 880.4 | 0.99× | +0.7 |
### settings stock(pooled S0-S3) vs coldB
| screenshot | 874.3 | 881.3 | 0.99× | +0.8 |
### settings stock(pooled S0-S3) vs b2b
| screenshot | 874.3 | 904.3 | 0.97× | +3.4 |
### settings stock(pooled S0-S3) vs after
| screenshot | 874.3 | 695.1 | 1.26× | -20.5 |
### settings stock(pooled S0-S3) vs nobg1
| screenshot | 874.3 | 880.5 | 0.99× | +0.7 |
### settings stock(pooled S0-S3) vs nobg2
| screenshot | 874.3 | 974.6 | 0.90× | +11.5 |
### settings warm: stock vs adb2 / pipe
| screenshot | 872.0 | 732.0 | 1.19× | -16.1 |
| screenshot | 872.0 | 685.8 | 1.27× | -21.4 |
